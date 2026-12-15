//! Python / .NET 子进程执行核心
//!
//! **安全关键**：kill_tree / ChildRegGuard / RunLimits 逻辑一字不动；
//! 测试模块用 `super::is_live_group_leader` 等访问是经 `crate::bot_py` facade re-export。

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::AppHandle;

use super::procs::{
    cleanup_after_fail, cleanup_after_spawn_fail, kill_tree, silent_cmd, ChildRegGuard,
};
#[cfg(unix)]
use super::rlimit::{rlimit_warn_line, setrlimit_probe_cached, SetrlimitProbe};
use crate::bot::constants::PY_MAX_TIMEOUT_SECS;
use crate::bot::StopToken;
use crate::error::CommandError;
use crate::py::audit::py_audit;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyRunResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub duration_ms: u128,
    #[serde(default)]
    pub truncated: bool,
    /// 失败时保留下来的运行目录（脚本还在里面，可读回后改几行再跑）。
    /// 成功时为空——目录已连同产物一起清掉。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retained_dir: Option<String>,
    /// 搬进产物目录的产物文件绝对路径：工具侧据此给每个产物补落盘凭证
    /// （路径 + 内容哈希），否则它们只躺在盘上，谁都看不见
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub harvested: Vec<String>,
}

pub const OUTPUT_CAP: usize = 64 * 1024;
pub const DEFAULT_TIMEOUT_SECS: u64 = crate::bot::constants::PYTHON_TIMEOUT_SECS;

/// 带调用方天花板的钳制：工具路径传 `PY_MAX_TIMEOUT_SECS`，apps 用户直跑传
/// `APPS_MAX_TIMEOUT_SECS`——apps 声明的 1800s 天花板在执行层真实生效，
/// 而不是声明完被这条统一钳制悄悄折回 600。cap 不得低于 `DEFAULT_TIMEOUT_SECS`
/// （现役两个 cap 600/1800 都满足）。
pub fn resolve_timeout_with_cap(timeout_secs: Option<u64>, cap: u64) -> (u64, bool) {
    match timeout_secs {
        Some(s) if s > cap => (cap, true),
        Some(s) => (s, false),
        None => (DEFAULT_TIMEOUT_SECS, false),
    }
}

/// 写侧钳制（1..=PY_MAX_TIMEOUT_SECS）——设置页落盘前用。运行期钳制在
/// `resolve_timeout_with_cap` 但只在执行时生效：写下 10000、显示 10000、实跑 600——
/// 落盘值必须等于生效值，写侧先钳一遍。
pub fn clamp_timeout_secs(n: u64) -> u64 {
    n.clamp(1, PY_MAX_TIMEOUT_SECS)
}

pub fn mem_limit_bytes(timeout_secs: u64) -> u64 {
    timeout_secs
        .saturating_mul(8)
        .saturating_mul(1024 * 1024)
        .clamp(256 * 1024 * 1024, 2 * 1024 * 1024 * 1024)
}

pub fn cpu_limit_secs(timeout_secs: u64) -> u64 {
    timeout_secs.saturating_add(10)
}

/// 进程数上限（**仅 unix**：RLIMIT_NPROC）。fork 炸弹在运行窗口内可打满系统
/// 资源，超时杀组只是事后回收。
///
/// Windows 侧**没有进程数上限**：Job Object 的 LimitFlags 只设了进程内存、
/// 进程时间与 kill-on-close，没有 ACTIVE_PROCESS 限额——那边 fork 风暴只受
/// 内存/CPU/超时约束。补这一项要设 ActiveProcessLimit 并在 Windows 实机
/// 验证（半生效的限额比没有更危险），本轮只把口径写准。
///
/// **RLIMIT_NPROC 的语义是按用户计数**（不是按进程组）：上限必须盖住当前
/// 用户已有的全部进程再加余量，否则 Python 一启动自己就 EAGAIN（本机实测
/// 单用户数百进程时设 64 = 探测都过、首次 spawn 即死）。基数取探测时刻的
/// 用户进程数 + 64 余量：挡得住运行窗口内的进程风暴（风暴要在基数之上
/// 再造几百个进程才撞限），又不误杀正常并发。
#[cfg(unix)]
pub(crate) fn nproc_limit() -> u64 {
    nproc_limit_for(user_proc_count())
}

/// 基数 + 余量（纯函数，可测）。
#[cfg(unix)]
pub(crate) fn nproc_limit_for(base: u64) -> u64 {
    base.saturating_add(64).max(128)
}

/// 当前用户名关联的进程数（`ps -u <user>` 行数减表头；拿不到用户名/执行
/// 失败按 0 算——上限退到纯余量 128，仍比无限 Lind强者）。
#[cfg(unix)]
fn user_proc_count() -> u64 {
    let user = std::env::var("USER").unwrap_or_default();
    if user.is_empty() {
        return 0;
    }
    std::process::Command::new("ps")
        .args(["-u", &user, "-o", "pid="])
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count() as u64
        })
        .unwrap_or(0)
}

#[cfg(windows)]
#[path = "win_job.rs"]
pub(crate) mod win_job;

pub struct RunLimits {
    #[cfg(windows)]
    job: Option<win_job::JobGuard>,
}

impl RunLimits {
    pub fn new(_mem_bytes: u64, _cpu_secs: u64) -> Self {
        #[cfg(windows)]
        {
            Self {
                job: win_job::create(_mem_bytes, _cpu_secs),
            }
        }
        #[cfg(not(windows))]
        {
            Self {}
        }
    }

    /// 限额是否真的生效（Windows：Job Object 创建成功才有内存/CPU 限额）
    #[cfg(windows)]
    pub(crate) fn limits_active(&self) -> bool {
        self.job.is_some()
    }

    pub fn assign(&self, _child: &Child) {
        #[cfg(windows)]
        if let Some(j) = &self.job {
            win_job::assign(j, _child);
        }
    }

    pub fn terminate(&self) {
        #[cfg(windows)]
        if let Some(j) = &self.job {
            win_job::terminate(j);
        }
    }
}

/// 运行目录里的脚本正文文件名（模型写的那份，原样落盘）。
///
/// 正文与执行入口**分文件**：正文保持模型写的样子，报错行号才与模型自己的
/// 文件一一对应；入口只负责起看门狗后转交正文。
pub const SCRIPT_FILE: &str = "script.py";
/// 运行目录里的执行入口文件名（宿主生成）。
pub const ENTRY_FILE: &str = "run.py";

/// 执行入口正文：起看门狗后转交脚本正文。
///
/// 看门狗**不能拼进脚本正文**：拼进去 traceback 的行号会整体下移（unix 上 7 行），
/// 模型按报错行号去改自己的脚本就会改错行——而「照着报错行号只改那一行」正是
/// 长脚本不再整段重写的关键。正文单独放 script.py，行号才对得上。
///
/// 转交方式用 exec 而不是 runpy.run_path：后者会把 `sys.modules['__main__']`
/// 换成临时模块，multiprocessing 的 spawn 子进程据此回读主模块时读到的就是
/// script.py ——那份里没有看门狗，宿主崩了子进程会留下。exec 进 run.py 自己的
/// 全局里，`__file__` / `sys.modules['__main__'].__file__` 都还指着入口，
/// 与拆分前一致。
fn entry_source() -> String {
    let mut src = String::new();
    #[cfg(unix)]
    {
        // 看门狗自带 import os/threading/time
        src.push_str(PARENT_WATCHDOG);
        src.push('\n');
    }
    #[cfg(not(unix))]
    {
        src.push_str("import os as _wm_os\n");
    }
    src.push_str(
        "_wm_script = _wm_os.path.join(_wm_os.path.dirname(_wm_os.path.abspath(__file__)), 'script.py')\n",
    );
    // utf-8-sig：带 BOM 的脚本也能正常执行（拆前由解释器剥 BOM，拆后自己读要自己剥）
    src.push_str("with open(_wm_script, encoding='utf-8-sig') as _wm_f:\n");
    src.push_str("    exec(compile(_wm_f.read(), _wm_script, 'exec'), globals())\n");
    src
}

pub fn py_runs_root() -> std::path::PathBuf {
    std::env::temp_dir().join("wmessage-py-runs")
}

pub fn setup_run_dir(
    base: &std::path::Path,
    script: &str,
    input_json: Option<&str>,
) -> Result<std::path::PathBuf, String> {
    let dir = base.join(uuid::Uuid::new_v4().simple().to_string());
    let r = (|| -> Result<(), String> {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        // 正文（模型写的那份，原样）与执行入口（看门狗 + 转交正文）分文件：
        // 正文行号与模型自己的文件一一对应，报错行号才能直接照着改。
        std::fs::write(dir.join(SCRIPT_FILE), script).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(ENTRY_FILE), entry_source()).map_err(|e| e.to_string())?;
        if let Some(j) = input_json {
            std::fs::write(dir.join("params.json"), j).map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    r.map(|_| dir)
}

#[cfg(unix)]
pub const PARENT_WATCHDOG: &str = concat!(
    "import os as _wm_os, threading as _wm_th, time as _wm_tm\n",
    "def _wm_watchdog():\n",
    "    while True:\n",
    "        if _wm_os.getppid() <= 1:\n",
    "            _wm_os._exit(137)\n",
    "        _wm_tm.sleep(2)\n",
    "_wm_th.Thread(target=_wm_watchdog, daemon=True).start()",
);

// 闸门族（许可信号量 + EXITING / 停止复查）在 gate.rs：纯闸门语义与执行器
// 无依赖。这里 re-export 保持原调用路径不变（document.rs 仍从 py::runtime
// 取 py_gate_acquire；run_python 走带停止令牌的入口）。
#[cfg(test)]
pub(crate) use super::gate::{
    gate_test_lock, py_gate_acquire_for_test, PY_PERMITS, PY_RUN_MAX_CONCURRENT,
};
pub(crate) use super::gate::{py_gate_acquire, py_gate_acquire_with_stop};

pub static EXITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn mark_exiting() {
    EXITING.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
pub fn reset_exiting_for_test() {
    EXITING.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// Python 执行的失败种类（机器读）。
///
/// 为什么要有「种类」而不只是一句话：调用方要**如实上报**这次运行到底怎么了——
/// 「没能开始跑」「跑了但超时被杀」「跑了但被停止」是三回事，混成一句
/// 「运行启动失败」就是说谎了（超时那次程序明明跑起来了）。文案会改，种类是稳定的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PyFailKind {
    /// 没能开始跑：没装 Python、spawn 失败、运行目录建不出来、闸门拒发
    StartFailed,
    /// 跑起来了，但超过时长上限被强杀
    Timeout,
    /// 跑起来了，但被停止（用户 /stop、应用退出、子 agent 停滞超时收割）
    Stopped,
    /// 跑起来了，但出了别的错（等待子进程状态失败、被信号杀死等）
    Runtime,
}

/// Python 执行的失败：种类 + 人读原因。
///
/// 转 `CommandError` 仍是 DomainRule(python)——对外协议不变，只是把种类带到了
/// 调用方手上（`From<PyRunError>`）。
#[derive(Debug, Clone)]
pub struct PyRunError {
    pub kind: PyFailKind,
    pub msg: String,
}

impl std::fmt::Display for PyRunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl From<PyRunError> for CommandError {
    fn from(e: PyRunError) -> Self {
        CommandError::DomainRule {
            domain: "python".to_string(),
            reason: e.msg,
        }
    }
}

#[derive(Debug)]
pub struct RunFail {
    pub kind: PyFailKind,
    pub msg: String,
    pub spawn_not_found: bool,
}

pub fn run_python(
    app: &AppHandle,
    script: &str,
    input_json: Option<&str>,
    args: &[String],
    timeout_secs: Option<u64>,
    timeout_cap: u64,
    stop: Option<&StopToken>,
) -> Result<PyRunResult, PyRunError> {
    // 有界并发闸（许可 2）。EXITING 与停止复查在闸门内完成（等待前/唤醒后/
    // 拿到许可后），排队者过闸即拒——不会 spawn 出无人收割的孤儿进程
    let _gate = py_gate_acquire_with_stop(stop).map_err(|e| PyRunError {
        kind: PyFailKind::StartFailed,
        msg: e.message(),
    })?;
    run_python_ungated(
        app,
        script,
        input_json,
        args,
        timeout_secs,
        timeout_cap,
        stop,
    )
}

pub fn run_python_ungated(
    app: &AppHandle,
    script: &str,
    input_json: Option<&str>,
    args: &[String],
    timeout_secs: Option<u64>,
    timeout_cap: u64,
    stop: Option<&StopToken>,
) -> Result<PyRunResult, PyRunError> {
    // 看门狗不再拼进脚本正文：拼接会让 traceback 行号整体下移，模型按报错
    // 行号改自己的脚本就会改错行。看门狗改由执行入口承担（见 entry_source）。
    let mut py = match crate::py::env::cached_python() {
        Some(p) => p,
        None => {
            py_audit(app, "run_python err | kind=no_python");
            return Err(PyRunError {
                kind: PyFailKind::StartFailed,
                msg: "本机未检测到 Python。macOS 请安装 Command Line Tools；Windows 请到 python.org 安装并勾选 Add to PATH".to_string(),
            });
        }
    };

    let mut audit_sink = |line: &str| py_audit(app, line);
    let gen = crate::db::gen_dir(app).ok();
    for attempt in 0..2 {
        let dir = match setup_run_dir(&py_runs_root(), script, input_json) {
            Ok(d) => d,
            Err(e) => {
                audit_sink(&format!(
                    "run_python err | kind=setup_fail | {}",
                    crate::audit::escape_for_log(&e, 200)
                ));
                return Err(PyRunError {
                    kind: PyFailKind::StartFailed,
                    msg: format!("准备运行目录失败：{e}"),
                });
            }
        };
        match run_python_at(
            &py,
            Some(ENTRY_FILE),
            &dir,
            gen.as_deref(),
            args,
            timeout_secs,
            timeout_cap,
            &mut audit_sink,
            stop,
        ) {
            Ok(r) => return Ok(r),
            Err(f) => {
                if attempt == 0 && f.spawn_not_found {
                    crate::py::env::invalidate_python_cache();
                    if let Some(fresh) = crate::py::env::cached_python() {
                        py = fresh;
                        continue;
                    }
                }
                return Err(PyRunError {
                    kind: f.kind,
                    msg: f.msg,
                });
            }
        }
    }
    unreachable!("最多 2 次尝试，循环内必然返回")
}

/// 子进程环境裁剪 + 编码基线：子进程默认继承宿主全量环境，用户 shell 里
/// 导出的密钥（API token、数据库连接串之类）会原样进 app / run_python 脚本
/// 的可见范围。裁剪走 `procs::apply_child_env_allowlist`（与 MCP stdio / 受管
/// 服务同一应用点）；WM_* 业务变量由调用方在裁剪后显式补。编码基线原先只在
/// Windows 的 silent_cmd 里设，裁剪后统一显式补，不依赖宿主 shell 恰好带没带。
pub(crate) fn apply_child_env(cmd: &mut Command) {
    crate::bot::procs::apply_child_env_allowlist(cmd);
    cmd.env("PYTHONIOENCODING", "utf-8").env("PYTHONUTF8", "1");
}

/// 失败后给模型的提示：脚本还在哪、怎么改。
///
/// 「脚本没跑成」最贵的代价是模型把整段代码重写一遍（每次重写都重付一遍全文
/// 的输出 token）。留住脚本并给出路径，模型就能读回来只改出错的那几行。
fn retained_note(dir: &std::path::Path) -> String {
    format!(
        "（脚本已保留在 {}/{}，可 read_text_file 读回后只改出错的那几行，再用 run_python 的 scriptPath 重跑；报错行号与该文件一致）",
        dir.display(),
        SCRIPT_FILE
    )
}

/// 已 spawn 的受沙箱约束 Python 子进程（batch 与 session 共用的启动结果）
struct SpawnedPy {
    child: Child,
    limits: RunLimits,
    guard: ChildRegGuard,
    timeout_eff: u64,
}

/// 组装并 spawn 一个受沙箱约束的 Python 子进程。
///
/// batch（`run_python_at`）与 session（`spawn_python_session`）必须共用这一条
/// 启动路径：seatbelt 出网硬闸、环境变量白名单、rlimit/Job Object 限额、进程组
/// 隔离与子进程登记任何一项只落一边，都是给另一边留暗道。
#[allow(clippy::too_many_arguments)]
fn spawn_sandboxed_python(
    py: &str,
    entry: Option<&str>,
    dir: &std::path::Path,
    gen_dir: Option<&std::path::Path>,
    args: &[String],
    timeout_secs: Option<u64>,
    timeout_cap: u64,
    stdin: Stdio,
    audit: &mut dyn FnMut(&str),
) -> Result<SpawnedPy, RunFail> {
    let (timeout_eff, clamped) = resolve_timeout_with_cap(timeout_secs, timeout_cap);
    if clamped {
        audit(&format!(
            "run_python | timeout clamped | requested={} cap={timeout_cap}",
            timeout_secs.unwrap_or(0)
        ));
    }
    let mem_bytes = mem_limit_bytes(timeout_eff);
    let cpu_secs = cpu_limit_secs(timeout_eff);
    let limits = RunLimits::new(mem_bytes, cpu_secs);
    // Windows：Job Object 创建失败 → 内存/CPU 限额与 kill-on-close 三条全丢，
    // 静默降级等于限额不存在（脚本跑飞只剩超时杀树兜底）。必须留痕——
    // Unix 侧「未生效项必须 audit 留痕」是同一条口径，Windows 侧不能单边缺失
    #[cfg(windows)]
    if !limits.limits_active() {
        audit("windows job object 创建失败：本次无内存/CPU 限额（仅超时杀树兜底）");
    }

    let mut cmd = {
        #[cfg(target_os = "macos")]
        {
            // seatbelt 包装把 python 变成 sandbox-exec 的参数——python 路径坏时
            // spawn 恒成功（退出码 71 走脚本失败路径），NotFound 语义被吞。
            // 包装前对**含路径分隔符**的 py 做 metadata 校验（裸名走 PATH 解析，
            // 与未包装时语义一致，不能拿 metadata 误杀）；保住 spawn_not_found
            // 的缓存重试语义。
            if py.contains('/') {
                if let Err(e) = std::fs::metadata(py) {
                    audit(&format!(
                        "run_python err | kind=spawn_fail | {}",
                        crate::audit::escape_for_log(&e.to_string(), 200)
                    ));
                    cleanup_after_spawn_fail(dir, &limits);
                    return Err(RunFail {
                        kind: PyFailKind::StartFailed,
                        msg: format!("启动 Python 失败：{e}"),
                        spawn_not_found: e.kind() == std::io::ErrorKind::NotFound,
                    });
                }
            }
            // seatbelt 出网硬闸（fail-closed）：闸失效拒绝执行，无放行开关。
            // apps 与 run_python 走同一组装函数，闸自动同享。
            if let Err(why) = crate::py::seatbelt::seatbelt_probe_cached(audit) {
                audit(&format!(
                    "run_python err | kind=seatbelt_unavailable | {why}"
                ));
                cleanup_after_spawn_fail(dir, &limits);
                return Err(RunFail {
                    kind: PyFailKind::StartFailed,
                    msg: format!(
                        "Python 出网闸（macOS 沙箱）未生效，已拒绝执行：{why}；这是安全失败（fail-closed），请反馈开发者"
                    ),
                    spawn_not_found: false,
                });
            }
            let mut c = silent_cmd("sandbox-exec");
            c.arg("-p")
                .arg(crate::py::seatbelt::SEATBELT_PROFILE)
                .arg(py);
            c
        }
        #[cfg(not(target_os = "macos"))]
        {
            silent_cmd(py)
        }
    };
    apply_child_env(&mut cmd);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
        // S20 探测降级：逐资源——可用项照设；未生效/探测失败项不设但必须 audit 留痕
        // （探测失败 ≠ 可用，见 SetrlimitProbe）。进程组隔离与限额无关，必须保留
        //（kill_tree 的进程组杀依赖它），任何分支都不能丢。
        let support = setrlimit_probe_cached(py, audit);
        if let Some(w) = rlimit_warn_line(&support) {
            audit(&w);
        }
        let as_ok = support.rlimit_as == SetrlimitProbe::Available;
        let cpu_ok = support.rlimit_cpu == SetrlimitProbe::Available;
        let nproc_ok = support.rlimit_nproc == SetrlimitProbe::Available;
        let nproc = nproc_limit();
        if as_ok || cpu_ok || nproc_ok {
            // SAFETY: pre_exec 在 fork 后 exec 前运行，处于单线程上下文（POSIX 要求 async-signal-safe）。
            // libc::setrlimit 对 RLIMIT_AS / RLIMIT_CPU 是 async-signal-safe 调用。
            // mem_bytes / cpu_secs 来自 RunLimits，由调用方在子进程 spawn 前已 validate 非零。
            // process_group(0) 已将子进程设为新进程组，避免 setpgid 边界。
            // 部分可用（如裸 macOS：AS 被内核拒、CPU 可设）只设可用项；探测可用后此处
            // 再失败（环境突变的极端组合）仍 best-effort 静默，不回退硬失败。
            unsafe {
                cmd.pre_exec(move || {
                    if as_ok {
                        let mem = libc::rlimit {
                            rlim_cur: mem_bytes as libc::rlim_t,
                            rlim_max: mem_bytes as libc::rlim_t,
                        };
                        libc::setrlimit(libc::RLIMIT_AS, &mem);
                    }
                    if cpu_ok {
                        let cpu = libc::rlimit {
                            rlim_cur: cpu_secs as libc::rlim_t,
                            rlim_max: cpu_secs as libc::rlim_t,
                        };
                        libc::setrlimit(libc::RLIMIT_CPU, &cpu);
                    }
                    if nproc_ok {
                        let np = libc::rlimit {
                            rlim_cur: nproc as libc::rlim_t,
                            rlim_max: nproc as libc::rlim_t,
                        };
                        libc::setrlimit(libc::RLIMIT_NPROC, &np);
                    }
                    Ok(())
                });
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000 | 0x00000200);
    }
    if let Some(e) = entry {
        cmd.arg(e);
    }
    if let Some(g) = gen_dir {
        cmd.env("WM_GEN_DIR", g);
    }
    // TEMP/TMP/TMPDIR 指到本次运行的目录（子进程 cwd 就是它）：脚本 tempfile
    // 的临时文件不再落共享系统 /tmp——多用户机器上 params.json / 中间产物可被
    // 同机其他用户读；运行目录由超龄清扫统一回收，不残留。
    // WM_TMP_DIR 仍指系统临时目录：提示词拿它告诉模型「临时文件放哪」，模型
    // 可见的合法落点不该悄悄变成随时会被清扫的 run 目录。
    for tmp_key in ["TEMP", "TMP", "TMPDIR"] {
        cmd.env(tmp_key, dir);
    }
    cmd.env("WM_TMP_DIR", std::env::temp_dir());
    cmd.args(args)
        .current_dir(dir)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            audit(&format!(
                "run_python err | kind=spawn_fail | {}",
                crate::audit::escape_for_log(&e.to_string(), 200)
            ));
            cleanup_after_spawn_fail(dir, &limits);
            return Err(RunFail {
                kind: PyFailKind::StartFailed,
                msg: format!("启动 Python 失败：{e}"),
                spawn_not_found: e.kind() == std::io::ErrorKind::NotFound,
            });
        }
    };
    limits.assign(&child);
    let guard = ChildRegGuard::register(&child);
    Ok(SpawnedPy {
        child,
        limits,
        guard,
        timeout_eff,
    })
}

#[allow(clippy::too_many_lines)]
pub fn run_python_at(
    py: &str,
    entry: Option<&str>,
    dir: &std::path::Path,
    gen_dir: Option<&std::path::Path>,
    args: &[String],
    timeout_secs: Option<u64>,
    timeout_cap: u64,
    audit: &mut dyn FnMut(&str),
    stop: Option<&StopToken>,
) -> Result<PyRunResult, RunFail> {
    let SpawnedPy {
        mut child,
        limits,
        guard: _child_reg,
        timeout_eff,
    } = spawn_sandboxed_python(
        py,
        entry,
        dir,
        gen_dir,
        args,
        timeout_secs,
        timeout_cap,
        Stdio::null(),
        audit,
    )?;
    let timeout = Duration::from_secs(timeout_eff);

    use std::sync::mpsc;
    let child_stdout = child.stdout.take();
    let child_stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel();
    let tx_out = tx.clone();
    let stop_out = stop.cloned();
    // reader 线程的读取中断错误回传槽：join 后由主线程走 audit（eprintln
    // 在 GUI 下无人收，留痕意图落空）
    let out_read_err: std::sync::Arc<std::sync::Mutex<Option<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let err_read_err: std::sync::Arc<std::sync::Mutex<Option<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let out_err_slot = out_read_err.clone();
    let err_err_slot = err_read_err.clone();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut truncated = false;
        if let Some(s) = child_stdout {
            let (b, tr, e) = crate::py::io::read_capped_drain(
                crate::py::io::StopReader::new(s, stop_out),
                OUTPUT_CAP + 1024,
            );
            buf = b;
            truncated = tr;
            if let Some(e) = e {
                if let Ok(mut slot) = out_err_slot.lock() {
                    *slot = Some(e.to_string());
                }
            }
        }
        let _ = tx_out.send(("out", buf, truncated));
    });
    let tx_err = tx.clone();
    let stop_err = stop.cloned();
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut truncated = false;
        if let Some(s) = child_stderr {
            let (b, tr, e) = crate::py::io::read_capped_drain(
                crate::py::io::StopReader::new(s, stop_err),
                OUTPUT_CAP + 1024,
            );
            buf = b;
            truncated = tr;
            if let Some(e) = e {
                if let Ok(mut slot) = err_err_slot.lock() {
                    *slot = Some(e.to_string());
                }
            }
        }
        let _ = tx_err.send(("err", buf, truncated));
    });
    drop(tx);

    let start = Instant::now();
    let exit_code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) => {}
            Err(e) => {
                cleanup_after_fail(&mut child, &limits);
                audit(&format!("run_python err | kind=wait_fail | {e}"));
                crate::py::io::join_reader_threads(
                    out_handle,
                    err_handle,
                    (&out_read_err, &err_read_err),
                    audit,
                );
                return Err(RunFail {
                    kind: PyFailKind::Runtime,
                    msg: format!("等待子进程状态失败：{e}{}", retained_note(dir)),
                    spawn_not_found: false,
                });
            }
        }
        if start.elapsed() > timeout {
            cleanup_after_fail(&mut child, &limits);
            audit(&format!(
                "run_python err | kind=timeout | timeout_secs={}",
                timeout.as_secs()
            ));
            crate::py::io::join_reader_threads(
                out_handle,
                err_handle,
                (&out_read_err, &err_read_err),
                audit,
            );
            return Err(RunFail {
                kind: PyFailKind::Timeout,
                msg: format!(
                    "执行超时（{}s）已强制终止{}",
                    timeout.as_secs(),
                    retained_note(dir)
                ),
                spawn_not_found: false,
            });
        }
        if stop.is_some_and(|s| s.stopped()) {
            cleanup_after_fail(&mut child, &limits);
            audit("run_python err | kind=stopped");
            crate::py::io::join_reader_threads(
                out_handle,
                err_handle,
                (&out_read_err, &err_read_err),
                audit,
            );
            return Err(RunFail {
                kind: PyFailKind::Stopped,
                msg: format!("已停止{}", retained_note(dir)),
                spawn_not_found: false,
            });
        }
        std::thread::sleep(Duration::from_millis(50));
    };

    let (stdout, mut stderr, drained, truncated) =
        crate::py::io::drain_output(&rx, Duration::from_secs(2));
    if !drained {
        kill_tree(&mut child, &limits);
        audit("run_python warn | kind=drain_timeout | 孙进程占用管道已强杀进程组");
        stderr.push_str("\n（输出收集超时：孙进程占用管道，已强杀进程组）");
    }
    crate::py::io::join_reader_threads(
        out_handle,
        err_handle,
        (&out_read_err, &err_read_err),
        audit,
    );
    if truncated {
        audit(&format!(
            "run_python warn | kind=output_truncated | cap={OUTPUT_CAP}"
        ));
    }
    let duration_ms = start.elapsed().as_millis();
    let harvested = match gen_dir {
        Some(g) => crate::py::harvest::harvest_run_outputs(dir, g, audit),
        None => Vec::new(),
    };
    let Some(code) = exit_code else {
        // 无退出码 = 被信号杀死：脚本跑过了（可能跑了一半），目录留着给模型读回
        audit("run_python err | kind=exit_none | 无退出码，子进程疑似被信号杀死");
        let _ = finish_run_dir(dir, false, audit);
        return Err(RunFail {
            kind: PyFailKind::Runtime,
            msg: format!(
                "子进程异常终止（被信号杀死，无退出码）{}",
                retained_note(dir)
            ),
            spawn_not_found: false,
        });
    };
    // 退出码 0 = 脚本跑成了：目录连同产物一起清掉。
    // 非 0 = 脚本跑了但没跑成：目录留着（脚本在里面），模型读回改几行再跑。
    let retained_dir = finish_run_dir(dir, code == 0, audit);
    Ok(PyRunResult {
        stdout: crate::py::io::truncate_output(stdout),
        stderr: crate::py::io::truncate_output(stderr),
        exit_code: Some(code),
        duration_ms,
        truncated,
        retained_dir,
        harvested,
    })
}

/// 常驻会话子进程（session runtime）：stdin/stdout 走 NDJSON，生命周期由宿主驱动。
///
/// 与 batch 共用 `spawn_sandboxed_python`（seatbelt 出网硬闸 / 环境裁剪 /
/// rlimit 或 Job Object / 进程组 / 子进程登记同一条路径），并持有 Python 并发
/// 许可闸——会话存活期间占一个名额，退出/失败时随 Drop 归还。
pub struct PySessionProc {
    child: Child,
    limits: RunLimits,
    _child_reg: ChildRegGuard,
    _gate: super::gate::PyGateGuard,
    run_dir: std::path::PathBuf,
    timeout_eff: u64,
}

/// 启动 session 子进程：建运行目录（script.py / run.py 看门狗 / params.json）→
/// 共用沙箱 spawn（stdin piped）→ 返回可交互句柄。
#[allow(clippy::too_many_arguments)]
pub fn spawn_python_session(
    script: &str,
    input_json: Option<&str>,
    args: &[String],
    timeout_secs: Option<u64>,
    timeout_cap: u64,
    stop: Option<&StopToken>,
    audit: &mut dyn FnMut(&str),
) -> Result<PySessionProc, PyRunError> {
    let gate = py_gate_acquire_with_stop(stop).map_err(|e| PyRunError {
        kind: PyFailKind::StartFailed,
        msg: e.message(),
    })?;
    let mut py = match crate::py::env::cached_python() {
        Some(p) => p,
        None => {
            audit("run_python err | kind=no_python");
            return Err(PyRunError {
                kind: PyFailKind::StartFailed,
                msg: "本机未检测到 Python。macOS 请安装 Command Line Tools；Windows 请到 python.org 安装并勾选 Add to PATH".to_string(),
            });
        }
    };
    for attempt in 0..2 {
        let dir = match setup_run_dir(&py_runs_root(), script, input_json) {
            Ok(d) => d,
            Err(e) => {
                audit(&format!(
                    "run_python err | kind=setup_fail | {}",
                    crate::audit::escape_for_log(&e, 200)
                ));
                return Err(PyRunError {
                    kind: PyFailKind::StartFailed,
                    msg: format!("准备运行目录失败：{e}"),
                });
            }
        };
        match spawn_sandboxed_python(
            &py,
            Some(ENTRY_FILE),
            &dir,
            None,
            args,
            timeout_secs,
            timeout_cap,
            Stdio::piped(),
            audit,
        ) {
            Ok(sp) => {
                return Ok(PySessionProc {
                    child: sp.child,
                    limits: sp.limits,
                    _child_reg: sp.guard,
                    _gate: gate,
                    run_dir: dir,
                    timeout_eff: sp.timeout_eff,
                });
            }
            Err(f) => {
                if attempt == 0 && f.spawn_not_found {
                    crate::py::env::invalidate_python_cache();
                    if let Some(fresh) = crate::py::env::cached_python() {
                        py = fresh;
                        continue;
                    }
                }
                return Err(PyRunError {
                    kind: f.kind,
                    msg: f.msg,
                });
            }
        }
    }
    unreachable!("最多 2 次尝试，循环内必然返回")
}

impl PySessionProc {
    pub fn timeout_secs(&self) -> u64 {
        self.timeout_eff
    }

    pub fn take_stdin(&mut self) -> Option<std::process::ChildStdin> {
        self.child.stdin.take()
    }

    pub fn take_stdout(&mut self) -> Option<std::process::ChildStdout> {
        self.child.stdout.take()
    }

    pub fn take_stderr(&mut self) -> Option<std::process::ChildStderr> {
        self.child.stderr.take()
    }

    pub fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        self.child.try_wait()
    }

    /// 强杀整棵进程树并 reap（超时 / 停止 / 协议失败共用同一收尾路径）
    pub fn terminate(&mut self) {
        cleanup_after_fail(&mut self.child, &self.limits);
    }

    /// 运行目录收尾：成功删、失败留（与 batch 同口径）
    pub fn finish(&self, succeeded: bool, audit: &mut dyn FnMut(&str)) {
        let _ = finish_run_dir(&self.run_dir, succeeded, audit);
    }
}

impl Drop for PySessionProc {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            cleanup_after_fail(&mut self.child, &self.limits);
        }
    }
}

/// 跑完后的目录收尾：跑成了才清；没跑成留着（脚本在里面，模型要能读回）。
///
/// 返回留存目录路径（跑成时 None）。
fn finish_run_dir(
    dir: &std::path::Path,
    succeeded: bool,
    audit: &mut dyn FnMut(&str),
) -> Option<String> {
    if succeeded {
        let _ = std::fs::remove_dir_all(dir);
        return None;
    }
    prune_stale_run_dirs(audit);
    Some(dir.to_string_lossy().to_string())
}

/// 留存运行目录后顺手清一遍超龄的（保留期 1h，与启动时清扫同一口径）。
///
/// 只在启动时清扫的话，长会话里一次次失败会把临时目录堆起来；每次留存时
/// 顺带扫一遍，堆积就被压在一小时窗口内。
fn prune_stale_run_dirs(audit: &mut dyn FnMut(&str)) {
    let removed = crate::py::harvest::sweep_stale_py_runs_in(
        &py_runs_root(),
        Duration::from_secs(3600),
        std::time::SystemTime::now(),
    );
    if removed > 0 {
        audit(&format!("py_runs prune | removed={removed}"));
    }
}

/// 安全边界测试：许可闸 / 子进程登记 / 进程组判定 / kill_tree 收割。
///
/// 这四处都在「出事了会误伤系统或留下孤儿进程」的位置上，而正文全是平台相关
/// 的 spawn / signal 调用，靠 e2e 很难稳定复现失败路径，所以对可判定的部分
/// 直接断言。
#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::constants::APPS_MAX_TIMEOUT_SECS;
    use crate::py::procs::*;
    use crate::py::rlimit::*;

    /// 子进程不继承宿主全量环境：宿主进程里放一个伪造密钥，脚本打印自己的
    /// 环境里是否可见——白名单裁剪后必须不可见；PATH 这类地基变量仍在。
    #[test]
    fn py_child_env_does_not_inherit_host_secrets() {
        let Some(py) = crate::py::env::cached_python().or_else(crate::py::env::detect_python)
        else {
            return; // 本机无 python：跑不了真脚本，跳过
        };
        const CANARY: &str = "WM_HOST_SECRET_CANARY";
        std::env::set_var(CANARY, "leak-me");
        let script = format!(
            "import os\nprint('LEAK' if '{CANARY}' in os.environ else 'CLEAN', bool(os.environ.get('PATH')))"
        );
        let tmp = tempfile::tempdir().expect("临时目录");
        let dir = setup_run_dir(tmp.path(), &script, None).expect("运行目录应能建");
        let mut audit = |_line: &str| {};
        let r = run_python_at(
            &py,
            Some("run.py"),
            &dir,
            None,
            &[],
            Some(20),
            PY_MAX_TIMEOUT_SECS,
            &mut audit,
            None,
        )
        .expect("脚本应正常跑完");
        std::env::remove_var(CANARY);
        let out = r.stdout.trim().to_string();
        assert_eq!(
            out, "CLEAN True",
            "宿主密钥不得进子进程环境，PATH 等地基变量必须还在：{out:?}"
        );
    }

    /// 生产上限 → 资源限额：apps 天花板 1800s 时内存封顶 2GB、CPU = 上限 + 10。
    /// 这两个数是探针与 pre_exec 设限的依据，改天花板必须同步复核。
    #[test]
    fn production_ceiling_maps_to_resource_limits() {
        assert_eq!(
            mem_limit_bytes(APPS_MAX_TIMEOUT_SECS),
            2 * 1024 * 1024 * 1024
        );
        assert_eq!(
            cpu_limit_secs(APPS_MAX_TIMEOUT_SECS),
            APPS_MAX_TIMEOUT_SECS + 10
        );
    }

    /// 探针实跑：脚本从 argv 取生产上限值——改成 argv 传参后必须仍能跑出可解析结论
    /// （argv 索引写错 → stdout 缺标记 → ProbeError，这里会露馅）。
    #[cfg(unix)]
    #[test]
    fn setrlimit_probe_runs_with_argv_limits() {
        let Some(py) = crate::py::env::cached_python().or_else(crate::py::env::detect_python)
        else {
            // 本机无可用 python3：探针无从跑起，跳过（不是失败）
            return;
        };
        let support = run_setrlimit_probe(&py);
        assert!(
            !matches!(support.rlimit_as, SetrlimitProbe::ProbeError(_)),
            "AS 探测不该是「探测失败」：{support:?}"
        );
        assert!(
            !matches!(support.rlimit_cpu, SetrlimitProbe::ProbeError(_)),
            "CPU 探测不该是「探测失败」：{support:?}"
        );
    }

    /// 失败种类必须与实际发生的事对上：超时就是 Timeout，不能混成「启动失败」。
    /// 靠这个，调用方（程序页运行记录）才能如实上报而不是一律说启动失败。
    #[test]
    fn timeout_failure_is_tagged_as_timeout() {
        let Some(py) = crate::py::env::cached_python().or_else(crate::py::env::detect_python)
        else {
            // 本机无可用 python3：跑不了真脚本，跳过（不是失败）
            return;
        };
        let tmp = tempfile::tempdir().expect("临时目录");
        let dir = setup_run_dir(tmp.path(), "import time\ntime.sleep(30)\n", None)
            .expect("运行目录应能建");
        let mut audit = |_line: &str| {};
        let err = run_python_at(
            &py,
            Some("run.py"),
            &dir,
            None,
            &[],
            Some(1),
            PY_MAX_TIMEOUT_SECS,
            &mut audit,
            None,
        )
        .err()
        .expect("睡 30 秒而只给 1 秒必须失败");
        assert_eq!(err.kind, PyFailKind::Timeout, "超时必须是 Timeout 种类");
        assert!(err.msg.contains("超时"), "文案要说明是超时：{}", err.msg);
    }

    /// 许可归还：Drop 后可用许可数必须回到原值，否则闸会单向漏光，
    /// 跑着跑着所有 Python 任务一起挂死。
    #[test]
    fn gate_guard_returns_permit_on_drop() {
        // 许可池是进程级全局：并行跑会互抢（断言漂移 / 读到 0 再减一的下溢 panic）
        let _serial = gate_test_lock();
        let before = *crate::db::lock::lock_or_recover(&PY_PERMITS, "test");
        {
            let _g = py_gate_acquire_for_test();
            assert_eq!(
                *crate::db::lock::lock_or_recover(&PY_PERMITS, "test"),
                before - 1,
                "持有期间应占掉一个许可"
            );
        }
        assert_eq!(
            *crate::db::lock::lock_or_recover(&PY_PERMITS, "test"),
            before,
            "Drop 后许可必须归还"
        );
    }

    /// 有界并发：许可发完就不再发，拿到最后一个之后计数必须为 0。
    /// 这个断言锁住「许可数恒等于并发上限」——串行化过一次（std Mutex），
    /// 也可能不小心被改成无限发。
    #[test]
    fn gate_permits_are_bounded_and_exhaustible() {
        let _serial = gate_test_lock();
        let start = *crate::db::lock::lock_or_recover(&PY_PERMITS, "test");
        let mut held = Vec::new();
        for _ in 0..start {
            held.push(py_gate_acquire_for_test());
        }
        assert_eq!(
            *crate::db::lock::lock_or_recover(&PY_PERMITS, "test"),
            0,
            "许可发完后必须为 0（PY_RUN_MAX_CONCURRENT={PY_RUN_MAX_CONCURRENT}）"
        );
        drop(held);
        assert_eq!(
            *crate::db::lock::lock_or_recover(&PY_PERMITS, "test"),
            start,
            "全部归还后回到起始值"
        );
    }

    /// EXITING 置位后拒绝发许可，且**不**占用名额——否则每次退出都会把闸漏光。
    #[test]
    fn gate_refuses_when_exiting_without_leaking_permit() {
        let _serial = gate_test_lock();
        reset_exiting_for_test();
        let start = *crate::db::lock::lock_or_recover(&PY_PERMITS, "test");
        mark_exiting();
        let r = py_gate_acquire();
        reset_exiting_for_test();
        let err = match r {
            Ok(_) => panic!("EXITING 时不该发许可"),
            Err(e) => e,
        };
        assert!(matches!(err, CommandError::DomainRule { .. }), "{err:?}");
        assert_eq!(
            *crate::db::lock::lock_or_recover(&PY_PERMITS, "test"),
            start,
            "被拒的申请不得改变许可数"
        );
    }

    /// 子进程登记生命周期：register 进表、Drop 出表。
    /// 漏掉 Drop 会让 kill_all_py_children 对着已回收的 pid 反复 kill；
    /// 漏掉 register 则崩溃时收割不到任何进程。
    #[test]
    fn child_reg_guard_tracks_lifecycle() {
        let mut child = silent_cmd("sleep").arg("30").spawn().expect("应能起 sleep");
        let pid = child.id();
        {
            let _guard = ChildRegGuard::register(&child);
            assert!(
                crate::db::lock::lock_or_recover(py_children(), "test").contains(&pid),
                "register 后应在表内"
            );
        }
        assert!(
            !crate::db::lock::lock_or_recover(py_children(), "test").contains(&pid),
            "guard 析构后应出表"
        );
        let _ = child.kill();
        let _ = child.wait();
    }

    /// kill_tree 必须真正收割子进程，且调用后 child 已 wait 过（不留僵尸）。
    #[test]
    fn kill_tree_reaps_the_child() {
        let mut child = silent_cmd("sleep").arg("30").spawn().expect("应能起 sleep");
        // pid 必须在 kill 之前取（kill 后 pid 可能已被回收）；unix 专属断言才用它
        #[cfg(unix)]
        let pid = child.id();
        kill_tree(&mut child, &RunLimits::new(64 * 1024 * 1024, 10));
        assert!(
            !child
                .try_wait()
                .expect("wait 应可用")
                .is_some_and(|s| s.success()),
            "kill_tree 后子进程不该是成功退出状态"
        );
        // 进程确实不在了：unix 下 kill -0 对已回收 pid 返 ESRCH
        #[cfg(unix)]
        {
            let alive = unsafe { libc::kill(pid as i32, 0) } == 0;
            assert!(!alive, "pid {pid} 应已不存在");
        }
    }

    /// 进程组判定：越界 pid 必须直接拒判。getpgid 失败返回 -1，
    /// 而 i32::MAX 回绕也可能是 -1，等值比较会误判成「存活 leader」，
    /// 随后 kill_py_children 会执行 `kill -9 --1`——那会打到全系统所有进程。
    #[cfg(unix)]
    #[test]
    fn oversized_pid_never_counts_as_group_leader() {
        assert!(!is_live_group_leader(i32::MAX as u32 + 1));
        assert!(!is_live_group_leader(u32::MAX));
        // 常规范围内的死 pid 也必须判 false（getpgid 返 -1 ≠ pid）
        assert!(!is_live_group_leader(0));
    }

    /// kill_py_children 对非组长 / 不存在的 pid 一律不计数——
    /// 计数只反映「确实杀掉了几棵进程树」。
    #[cfg(unix)]
    #[test]
    fn kill_py_children_counts_only_live_group_leaders() {
        assert_eq!(
            kill_py_children(&[0, i32::MAX as u32 + 1]),
            0,
            "非组长/越界 pid 不应计入击杀数"
        );
        assert_eq!(kill_py_children(&[]), 0, "空列表应返 0");
    }

    /// 组存活判定的护栏：pid 0 与超 i32 上限的 pid 一律判「不在」。
    ///
    /// pid 0 在 kill 语义里是「调用方自己的进程组」；超上限的 pid 转 i32
    /// 会回绕成负数 → `kill -9 --1` 打到全系统所有进程。
    #[cfg(unix)]
    #[test]
    fn process_group_alive_rejects_dangerous_pids() {
        assert!(
            !process_group_alive(0),
            "pid 0 = 调用方自己的组，不能当目标"
        );
        assert!(
            !process_group_alive(i32::MAX as u32 + 1),
            "超 i32 上限（回绕成 --1）必须拒判"
        );
        assert!(!process_group_alive(u32::MAX));
    }

    /// 本进程所在的组必然还在——判据不能把「自己人」也拒掉。
    #[cfg(unix)]
    #[test]
    fn process_group_alive_accepts_the_group_we_are_in() {
        // SAFETY: getpgrp 无参数、无内存影响。
        let pgid = unsafe { libc::getpgrp() };
        assert!(pgid > 0);
        assert!(
            process_group_alive(pgid as u32),
            "本进程所在组应判为在（否则孙进程占管道那条路径再也杀不掉组）"
        );
    }

    /// 接线守卫：kill_tree 的进程组杀必须先过护栏（测试随函数迁 procs.rs 扫新文件）。
    ///
    /// 少了护栏就是 `kill -9 -{pid}` 无条件执行——pid 转 i32 回绕即
    /// `kill -9 --1`，杀光本用户所有进程。纯函数护栏测不到调用点，
    /// 故扫源码钉住。
    #[cfg(unix)]
    #[test]
    fn kill_tree_checks_the_group_before_killing_it() {
        let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/py/procs.rs"))
            .expect("应能读到自己");
        let start = src.find("pub fn kill_tree").expect("应有 kill_tree");
        let rest = &src[start..];
        let end = rest[1..]
            .find("\npub fn ")
            .map(|i| i + 1)
            .unwrap_or(rest.len());
        let func = &rest[..end];
        assert!(
            func.contains("process_group_alive"),
            "进程组杀前必须过护栏（pid 0 / 回绕 / 组已不在）"
        );
        assert!(
            !func.contains("as i32"),
            "pid 不得直接转 i32（回绕成负数即 kill -9 --1）"
        );
    }
}
