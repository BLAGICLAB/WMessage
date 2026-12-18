use super::super::types::{BotConfig, PermMode, ToolRule};
use super::{apply_perm_mode, clamp_agent_params, sanitize_tool_rules};

fn rule(tool: &str, action: &str) -> ToolRule {
    ToolRule {
        tool: tool.into(),
        action: action.into(),
    }
}

/// 授权档位落盘：两档原样写，退役值/非法值按 ask 归一。
///
/// 非法值必须落到 **ask**（弹窗）而不是 yolo（全放行）：这里是唯一一处
/// 「用户在前端点了某个东西」直接变成「机器人放行多大」的边界，
/// 传错值就当成最宽档处理等于凭空放宽权限。
#[test]
fn apply_perm_mode_normalizes_illegal_to_ask() {
    for (input, want) in [
        ("ask", PermMode::Ask),
        ("yolo", PermMode::Yolo),
        (" yolo ", PermMode::Yolo),
        // 退役档与非法值同口径：一律落 ask，绝不落 yolo
        ("strict", PermMode::Ask),
        ("auto", PermMode::Ask),
        ("YOlo", PermMode::Ask),
        ("bogus", PermMode::Ask),
        ("", PermMode::Ask),
    ] {
        let mut cfg = BotConfig::default();
        let got = apply_perm_mode(&mut cfg, input);
        assert_eq!(got, want, "input={input:?}");
        // 落盘的是归一后的字符串，不是原始入参：否则下次读侧又按
        // from_cfg 归一次，界面上显示的档位与文件里的会对不上
        assert_eq!(
            cfg.perm_mode.as_deref(),
            Some(want.as_str()),
            "input={input:?} 落盘值应归一"
        );
    }
}

/// 档位切换不能碰别的字段：窄命令只动 perm_mode，
/// 整份回写会覆盖设置页并发修改的白名单/开关。
#[test]
fn apply_perm_mode_touches_only_perm_mode() {
    let mut cfg = BotConfig {
        tool_rules: sanitize_tool_rules(Some(vec![rule("edit_file", "ask")])),
        python_timeout_secs: Some(120),
        perm_mode: Some("ask".into()),
        ..Default::default()
    };
    let before_rules = cfg.tool_rules.clone();
    apply_perm_mode(&mut cfg, "yolo");
    assert_eq!(cfg.perm_mode.as_deref(), Some("yolo"));
    assert_eq!(
        cfg.python_timeout_secs,
        Some(120),
        "python_timeout_secs 不该被动过"
    );
    assert_eq!(cfg.tool_rules, before_rules, "tool_rules 不该被动过");
}

/// 落盘值 = 生效值：越界配置必须在写侧就被钳到运行时真正认的那个数。
///
/// 写侧不钳 = 设置页显示用户设的值、运行时按另一个值走（用户看到的和
/// 实际生效的不是一回事）。三个保留键（Python 超时 / final 自检间隔 /
/// verifier 重试）逐个验证落盘值 = 生效值。
#[test]
fn clamp_agent_params_makes_stored_value_equal_effective_value() {
    let mut cfg = BotConfig {
        python_timeout_secs: Some(10_000),
        final_selfcheck_round_gap: Some(999),
        verifier_retry_max: Some(999),
        ..Default::default()
    };
    clamp_agent_params(&mut cfg);
    assert_eq!(
        cfg.python_timeout_secs,
        Some(crate::py::runtime::clamp_timeout_secs(10_000)),
        "Python 超时写侧此前不钳：设置页显示 10000、运行时按上限跑"
    );
    assert_eq!(
        cfg.python_timeout_secs,
        Some(crate::bot::constants::PY_MAX_TIMEOUT_SECS),
        "落盘值必须等于生效值（天花板常量一改这里跟着走）"
    );
    assert_eq!(
        cfg.final_selfcheck_round_gap,
        Some(crate::bot::constants::FINAL_SELFCHECK_ROUND_GAP_CAP)
    );
    assert_eq!(
        cfg.verifier_retry_max,
        Some(crate::bot::params::clamp_verifier_retry_max(999))
    );
}

/// 钳制不碰「未配置」这一态：None 仍是 None（= 用内置默认）。
#[test]
fn clamp_agent_params_keeps_none() {
    let mut cfg = BotConfig::default();
    clamp_agent_params(&mut cfg);
    assert_eq!(cfg.python_timeout_secs, None, "未配置不该被写成 0 之类的值");
    assert_eq!(cfg.final_selfcheck_round_gap, None);
    assert_eq!(cfg.verifier_retry_max, None);
}
