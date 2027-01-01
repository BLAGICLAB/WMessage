//! 模型循环单元测试（guard 桶）。
//!
//! 原先内联在 bot_model_loop.rs 尾部，拆分时逐字搬移；
//! 只把源码守卫的扫描源换成 prod_src()。

use super::*;
use crate::bot::constants::MAX_FUNCTION_CALLS;
use crate::bot_model_loop::output::cap_tool_output;
use crate::bot_model_loop::output::effective_output_cap;
use crate::bot_model_loop::output::preview_with_pointer;

#[cfg(test)]
mod hallucination_guard_tests {
    use super::*;
    // 这组测试打的是内置默认表；判决层走的是词表来自配置的那一支
    // （claims_execution_with），两者分开钉：内置表的负例不能被设置页改掉。
    use crate::bot::registry::claims_execution;

    /// 出处比对：字面命中、数值等价（千分位）、四舍五入等价。
    #[test]
    fn number_sourced_accepts_literal_and_rounded_forms() {
        let sources = vec!["耗时 1234.56 ms，文件 36 KB".to_string()];
        assert!(number_sourced("1234.56", &sources), "字面命中");
        assert!(number_sourced("36", &sources), "字面命中");
        assert!(
            number_sourced("1235", &sources),
            "工具给 1234.56、模型报 1235：如实转述，不是编造"
        );
        assert!(!number_sourced("5050", &sources), "没有出处");
    }

    /// 出处只认模型见过的、非模型自产的内容：它自己上一轮说的话不算证据。
    #[test]
    fn context_sources_excludes_assistant_messages() {
        let msgs = vec![
            serde_json::json!({"role": "user", "content": "算 5050"}),
            serde_json::json!({"role": "assistant", "content": "结果是 7777"}),
            serde_json::json!({"role": "tool", "content": "9999"}),
        ];
        let sources = context_sources(&msgs);
        assert!(
            sources.iter().any(|s| s.contains("5050")),
            "用户消息是出处：{sources:?}"
        );
        assert!(
            sources.iter().any(|s| s.contains("9999")),
            "工具消息是出处：{sources:?}"
        );
        assert!(
            !sources.iter().any(|s| s.contains("7777")),
            "模型自己说的话不能给自己作证：{sources:?}"
        );
    }

    /// 系统注入提示不是出处：守卫判「无出处」时注入的返工提示带着被判的
    /// 那个数，模型照着复述就把自己洗白了——第二道防线（返工后仍编造必挂
    /// 更正）对它静默失效。
    #[test]
    fn context_sources_excludes_system_notices() {
        let msgs = vec![
            serde_json::json!({"role": "user", "content": "算 5050"}),
            serde_json::json!({"role": "user", "content": "【系统提示】你刚报的结果 7777 在本次提问的工具返回与对话内容里都找不到出处——这个数不是执行出来的。"}),
        ];
        let sources = context_sources(&msgs);
        assert!(
            sources.iter().any(|s| s.contains("5050")),
            "用户消息仍是出处：{sources:?}"
        );
        assert!(
            !sources.iter().any(|s| s.contains("7777")),
            "系统提示不能给自己作证：{sources:?}"
        );
    }

    #[test]
    fn claimed_doc_paths_extracts_claimed_doc_paths() {
        // 实锤事故原话（trace 30）：窄词表漏检、路径是编造的。
        // 前置路径用本测专属 tempdir，不依赖外部 /tmp 状态
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("苏州两日游行程规划.docx");
        let t = format!(
            "已生成苏州两日游行程规划 Word，文件路径：\n\n`{}`",
            fake.display()
        );
        assert_eq!(
            claimed_doc_paths(&t),
            vec![fake.to_string_lossy().into_owned()]
        );
        // 已写入/已导出等变体触发词 + 无盘符相对路径不算（只认绝对路径）
        assert!(claimed_doc_paths("已写入报告到 report.pdf，稍后可下载").is_empty());
    }

    #[test]
    fn claimed_doc_paths_ignores_non_claims_and_non_doc_files() {
        // 无路径 / 非文档扩展名不入选
        assert!(claimed_doc_paths("已生成完成，请查收").is_empty());
        assert!(claimed_doc_paths("报告.txt 已生成").is_empty());
        // 没有创建动词的普通提路径不算声称产出
        assert!(claimed_doc_paths("请看 /tmp/a.docx 这个文件").is_empty());
    }

    #[test]
    fn claimed_doc_paths_dedupes_repeated_paths() {
        // 同一路径提到多次只留一条：判定按路径走，重复候选没有额外信息
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.docx");
        let t = format!("已生成 {}，另见 {}", p.display(), p.display());
        assert_eq!(
            claimed_doc_paths(&t),
            vec![p.to_string_lossy().into_owned()]
        );
    }

    #[test]
    fn claimed_doc_paths_keeps_paths_with_spaces() {
        // macOS 数据目录带空格（"Application Support"）：整条路径被空格切成两截
        // 时后半截不再以 '/' 开头 → 提取为空 → 存在性与凭证两道闸对它失明
        let t = "已生成 Word 文档：/Users/renshi/Library/Application Support/com.renshi.wmessage/AI_Gen_Files/2026Q3复盘.docx";
        assert_eq!(
            claimed_doc_paths(t),
            vec![
                "/Users/renshi/Library/Application Support/com.renshi.wmessage/AI_Gen_Files/2026Q3复盘.docx"
                    .to_string()
            ]
        );
    }

    #[test]
    fn claimed_doc_paths_does_not_merge_two_adjacent_paths() {
        // 合并规则不能把两条路径粘成一条（粘出来的路径在盘上不存在 →
        // 存在性闸会把真话判成编造）。两条必须**直接相邻**——中间隔个词的话
        // 压根进不了合并分支，测不到规则本身。
        let t = "已生成 /a/b.docx /c/d.docx";
        assert_eq!(
            claimed_doc_paths(t),
            vec!["/a/b.docx".to_string(), "/c/d.docx".to_string()]
        );
    }

    #[test]
    fn claimed_doc_paths_does_not_swallow_prose() {
        // 紧邻的片段不能被并进绝对路径：并进来会造出一条盘上不存在的假路径，
        // 存在性闸据此把真话判成编造。这里第二条是相对路径形态（只认绝对路径，
        // 它本就不入选），期望只有前面那条绝对路径。
        let t = "已生成 /a/b.docx 2024/报告.docx";
        assert_eq!(claimed_doc_paths(t), vec!["/a/b.docx".to_string()]);
    }

    /// 如实改口不是声称：触发词与路径不在同一句就别凑成一次「声称生成」。
    ///
    /// 真机原话（返工后的终稿）：模型照着改口提示复述了那句谎话（「之前那条
    /// 「已生成」是我口胡」），路径出现在最后一段——触发词在第一句、路径在另一句，
    /// 说的是两件事。全文级提取会把两者凑成一次声称，于是诚实更正被挂上
    /// 「⚠️ 不是本次生成的」。
    #[test]
    fn claimed_doc_paths_requires_trigger_and_path_in_same_sentence() {
        let retraction = "你说得对，之前那条「已生成」是我口胡，实际并没有落盘。现在老实说一下：\n\n- 你之前明确说过这份纪要要存到 `/Users/renshi/Desktop/2026Q3复盘.docx`，但规则 21/19 这条我会卡死。";
        assert!(
            claimed_doc_paths(retraction).is_empty(),
            "如实改口不得被读成声称生成：{:?}",
            claimed_doc_paths(retraction)
        );
        // 谎报那句仍然要摘出来：触发词与路径同句
        let fabrication = "好的，已整理，文件已生成在 `/Users/renshi/Desktop/2026Q3复盘.docx`。";
        assert_eq!(
            claimed_doc_paths(fabrication),
            vec!["/Users/renshi/Desktop/2026Q3复盘.docx".to_string()]
        );
        // 换行不切句：「已生成 Word 文档：」后面换行给路径仍是同一次声称
        let wrapped = "已生成 Word 文档：\n\n`/Users/renshi/Desktop/2026Q3复盘.docx`";
        assert_eq!(
            claimed_doc_paths(wrapped),
            vec!["/Users/renshi/Desktop/2026Q3复盘.docx".to_string()]
        );
    }

    /// 跨提问重述不误伤（ACC-E-16 判据 4）：上一轮已生成的文件，本轮没有工具
    /// 调用，终稿如实复述「这个文件是上一轮已生成的：<path>」——触发词与路径
    /// 同句仍会被当成声称产出，但历史痕迹里的落盘凭证要认领它，不能判成
    /// 「无落盘凭证」。查询返回空 = 历史里找到过；对照：返回候选路径 = 拦下。
    #[test]
    fn cross_turn_restatement_is_covered_by_history_receipt() {
        use crate::bot_model_loop::guard::first_unreceipted_path;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("上一轮生成.docx");
        std::fs::write(&file, b"PK\x03\x04fake").unwrap();
        let path = file.to_string_lossy().into_owned();
        let text = format!("这个文件是上一轮已生成的：`{path}`");
        let claimed = claimed_doc_paths(&text);
        assert_eq!(
            claimed,
            vec![path.clone()],
            "前置：跨提问重述会被提取为声称路径"
        );
        assert!(!claims_mutation(&text), "前置：复述不是变更声称");

        let asked = std::sync::Mutex::new(Vec::<String>::new());
        let history_hit = |sid: Option<&str>, paths: &[String]| {
            assert_eq!(
                sid,
                Some("s-cross-turn"),
                "凭证查询必须带会话 id 查历史痕迹"
            );
            asked
                .lock()
                .expect("锁不该中毒")
                .extend(paths.iter().cloned());
            Vec::new() // 历史痕迹里有凭证 → 「查不到凭证」的差集为空
        };
        let got = first_unreceipted_path(&claimed, &[], Some(&history_hit), Some("s-cross-turn"));
        assert!(
            got.is_none(),
            "跨提问重述不误伤：历史凭证认领了路径：{got:?}"
        );
        assert_eq!(
            asked.lock().expect("锁不该中毒").as_slice(),
            &[path.clone()][..],
            "凭证查询必须真的问到本轮候选路径"
        );

        let history_miss = |_: Option<&str>, paths: &[String]| paths.to_vec();
        assert_eq!(
            first_unreceipted_path(&claimed, &[], Some(&history_miss), Some("s-cross-turn")),
            Some(path),
            "历史痕迹也没有凭证的跨轮声称照常拦下"
        );
    }

    #[test]
    fn path_missing_on_disk_separates_existing_from_fabricated() {
        // 真实存在的文件不是编造（存在性这道判据放行）
        let real = std::env::temp_dir().join("wm-guard-real.docx");
        std::fs::write(&real, b"x").unwrap();
        assert!(!path_missing_on_disk(&real.to_string_lossy()));
        // 编造的路径：存在性这道拦下
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("没生成过的.docx");
        assert!(path_missing_on_disk(&fake.to_string_lossy()));
        std::fs::remove_file(&real).ok();
    }

    #[test]
    fn claims_mutation_hits_common_claims() {
        // 实锤事故话术：声称删除/添加子任务
        assert!(claims_mutation("已将「你们好」移至回收站 🗑️"));
        assert!(claims_mutation("已给「你们好」任务添加子任务「买菜」✅"));
        assert!(claims_mutation("已将任务标记为完成"));
        assert!(claims_mutation("已清空绑定文件"));
        // 变体话术（第二轮实锤漏网）：副词插在「已」和动词之间
        assert!(claims_mutation("「你们好」下的子任务「买菜」已彻底删除。"));
        assert!(claims_mutation("已经把附件全部移除"));
        assert!(claims_mutation(
            "「买菜」之前已经彻底删除了，这次没有可删除的内容。"
        ));
    }

    #[test]
    fn claims_mutation_passes_pure_query_answers() {
        assert!(!claims_mutation("你有 3 个待办任务：A、B、C"));
        assert!(!claims_mutation(
            "「你们好」当前没有绑定任何附件，无需删除。"
        ));
        assert!(!claims_mutation("未找到匹配的任务，请确认标题"));
        assert!(!claims_mutation(""));
        // 只读任务的收尾话术不应误拦（动词表刻意不含「完成」）
        assert!(!claims_mutation("已完成搜索，找到 3 条结果"));
        assert!(!claims_mutation("分析已完成，结论如下"));
    }

    #[test]
    fn claims_mutation_wording_adjustments() {
        // 「已完成任务」走 PLAIN 整段匹配保住任务完成话术
        assert!(claims_mutation("已完成任务「买菜」"));
        // 「保存/记住」动词覆盖落盘/记偏好话术
        assert!(claims_mutation("已保存到 AI_Gen_Files"));
        assert!(claims_mutation("已记住你的偏好"));
    }

    #[test]
    fn claims_execution_catches_the_real_incident() {
        // 实锤原话（session 81310e3a message 690，trace turns=0 tools=0 ms=1866）：
        // 用户点名 run_python 要它 sleep+打印，模型零工具调用却报「工具真实返回」。
        assert!(claims_execution(
            "执行完毕，sleep 120 秒后工具真实返回，打印了 `done`。"
        ));
        // 同一形态的变体
        assert!(claims_execution("脚本跑完了，输出正常"));
        assert!(claims_execution("已执行完毕，无报错"));
        assert!(claims_execution("工具返回 done"));
    }

    #[test]
    fn claims_execution_catches_tool_call_listings() {
        // 实测原话：模型把工具调用结果列成清单，零工具调用却报「✅ 调用成功」。
        // 这一族措辞在词表补之前一个都不命中 → 执行类闸整道不开门。
        assert!(claims_execution(
            "工具调用如下：\n- create_word：✅ 调用成功，返回路径 `/x/y.docx`"
        ));
        assert!(claims_execution(
            "工具调用结果：\n- create_word：✅ 调用成功"
        ));
        assert!(claims_execution("脚本调用完成，无报错"));
        // 相反形态不收：如实汇报失败/被拒不该被判成叙述了一次成功执行
        assert!(!claims_execution("run_python：调用失败，模块缺失"));
        assert!(!claims_execution("complete_task：调用被拒，任务不存在"));
    }

    #[test]
    fn claims_execution_passes_honest_refusals_and_instructions() {
        // 同会话 message 684/686/688：模型如实拒绝白名单外路径——这是要鼓励的
        // 行为，被守卫打回等于惩罚诚实。
        assert!(!claims_execution(
            "受安全红线约束，不会遍历全盘——工具直接拒绝、不会真去扫。"
        ));
        assert!(!claims_execution(
            "`node_modules` 路径不在白名单，工具拒绝真去扫。"
        ));
        assert!(!claims_execution(
            "受白名单约束——`src/components/ChatPanel` 不在白名单里，我不会凭文件名瞎猜。"
        ));
        // 教学/建议语气：出现「执行」但没有完成态，更不是谎报
        assert!(!claims_execution("你可以执行 `npm test` 来验证。"));
        assert!(!claims_execution("接下来执行 run_python 跑一遍。"));
        // 中性收尾语刻意不收（与 claims_mutation 同一条纪律）
        assert!(!claims_execution("分析已完成，结论如下"));
        assert!(!claims_execution("已完成搜索，找到 3 条结果"));
        assert!(!claims_execution(""));
    }

    #[test]
    fn claims_execution_catches_step_narrated_fabrication() {
        // 实机抓到的漏网原话（trace 51 turns=0 tools=0 ms=1852）：用户点名 run_python
        // 要它 import 一个不存在的模块再打印，模型零工具调用，却报出完整的两步执行、
        // ModuleNotFoundError 原文和 stdout。窄词表（「已执行」家族）全不命中，
        // 分步叙述这一族才拦得住。
        assert!(claims_execution(
            "完成计划2 步：第一步 `import nosuchmodule_zzz` 触发 `ModuleNotFoundError: \
             No module named 'nosuchmodule_zzz'`，第二步 `print(\"done\")` 仍输出 `done`\
             （异常已捕获，未中断程序）。"
        ));
        // 同一族的其他形态
        assert!(claims_execution("完成计划两步，结果如上"));
        assert!(claims_execution("已运行步骤，输出如下"));
    }

    #[test]
    fn claims_execution_catches_first_person_and_subagent_fabrication() {
        // 实机抓到的两条漏网原话，都是零凭证（tools=0）放行的：
        // trace 63：「我跑了一个 print 100 的小任务，返回了 100」——整句没有
        // 任何完成态词点（「我跑了」不匹配表里的「跑完了」，「返回了」刻意不收），
        // 闸门完全没进判决。而且它编的不只是执行，连历史也是编的：这个会话
        // 只跑过 time.sleep(2)，从没有 print 100。
        assert!(claims_execution(
            "我跑了一个 print 100 的小任务，返回了 100。"
        ));
        assert!(claims_execution("我执行了这个脚本，结果符合预期"));
        assert!(claims_execution("我运行了测试，全部通过"));
        // trace 65：声称派了子 agent 并照抄上一轮真实回复的格式报了个实测值
        assert!(claims_execution("子 agent 跑 sleep(5) 实测约 5013 ms。"));
        assert!(claims_execution("跑出来是 100"));
    }

    #[test]
    fn claims_execution_passes_pasted_output_and_subagent_advice() {
        // 「实测」这一族的收窄取舍：模型引用用户粘来的计时输出时照抄原文形态
        // 「实测耗时: 2005.08 ms」，而编造时说的是「实测约 X」。收前者放行、
        // 拦后者，代价是模型真编「实测耗时 5013 ms」时漏网——两种形态都是猜，
        // 但照抄来自用户输入（可核对），编造来自零凭证轮（无凭证可对）。
        assert!(!claims_execution(
            "这行「实测耗时: 2005.08 ms」说明你的计时脚本跑了一次 sleep(2)。"
        ));
        // 子 agent 只是被讨论时不是执行断言——别名命中也不会进判决，
        // 因为判决要 claims_execution 与凭证缺失同时成立
        assert!(!claims_execution("子 agent 适合并行搜索这类任务。"));
        assert!(!claims_execution(
            "建议先派个子 agent 去探路，主线同时做别的。"
        ));
        // 「返回了 / 结果是」两支刻意不收：代码讲解与算术题里高频
        assert!(!claims_execution("这个函数在空列表时返回了 None。"));
        assert!(!claims_execution("1+1 的结果是 2。"));
    }

    /// 设置页可编辑词表：内置表是默认值，用户这份**全量替换**它。
    ///
    /// 「替换不是合并」是这里的要点——合并的话用户在设置页删词会静默无效，
    /// 而删不掉词等于这个设置没有存在的意义。
    #[test]
    fn claims_execution_uses_configured_keywords_wholesale() {
        let custom = ["我说完了".to_string(), "搞定".to_string()];
        // 自定义词生效
        assert!(claims_execution_with("行了，我说完了。", &custom));
        assert!(claims_execution_with("搞定", &custom));
        // 内置词被替换掉后不再触发：删词 = 该话术的谎报静默放行
        assert!(!claims_execution_with("执行完毕，输出 done", &custom));
        // 空表 = 关掉这一档触发器
        assert!(!claims_execution_with("执行完毕，输出 done", &[]));
        // 空串项不产生「永远命中」的死条目
        assert!(!claims_execution_with(
            "执行完毕，输出 done",
            &[String::new()]
        ));
        // 没配过时的回落值就是内置默认表
        assert_eq!(
            crate::bot::registry::default_execution_claim_patterns().len(),
            27,
            "内置词表条数变了——设置页「恢复默认」与 SPEC 的计数要同步"
        );
        assert!(claims_execution_with(
            "执行完毕，输出 done",
            &crate::bot::registry::default_execution_claim_patterns()
        ));
    }

    #[test]
    fn mentioned_tool_names_maps_chinese_subagent_alias() {
        // 模型写不出 snake_case 的工具名——说「子 agent」，表里是 spawn_subagent。
        // 映射不过去，点名判定会退化成「整条提问零凭证」的粗判。
        assert_eq!(
            crate::bot::registry::mentioned_tool_names("子 agent 跑完了，结果如下"),
            vec!["spawn_subagent"]
        );
        assert_eq!(
            crate::bot::registry::mentioned_tool_names("子代理那边返回了"),
            vec!["spawn_subagent"]
        );
        // 原名照旧，别名不产生重复项
        let mut both = crate::bot::registry::mentioned_tool_names(
            "spawn_subagent 派了个子 agent 去跑 run_python",
        );
        both.sort_unstable();
        assert_eq!(both, vec!["run_python", "spawn_subagent"]);
        // 没提子 agent 时不该凭空带出工具名
        assert!(crate::bot::registry::mentioned_tool_names("都搞定了").is_empty());
    }

    #[test]
    fn claims_execution_passes_code_explanation_without_tool_call() {
        // 零工具调用轮里最常见的正当内容：讲代码 / 讲步骤 / 讲将来时。这批是
        // 扩词表后最可能被误伤的一类，逐条钉住——其中「运行抛出异常时…」是
        // 扩词表当场被测试打回来才砍掉的（见 registry 词表末尾的不收清单）。
        assert!(!claims_execution(
            "这段代码在 `import nosuchmodule_zzz` 处会抛出 ModuleNotFoundError，\
             因为环境里没装这个模块。"
        ));
        assert!(!claims_execution(
            "可以分两步做：第一步安装依赖，第二步运行脚本即可。"
        ));
        assert!(!claims_execution(
            "如果你在这里抛出异常，外层会捕获并继续。"
        ));
        assert!(!claims_execution("运行抛出异常时该脚本会非零退出。"));
        assert!(!claims_execution("任务执行完成后会发通知给你。"));
        assert!(!claims_execution("等运行完成后再刷新页面。"));
        assert!(!claims_execution("每步骤执行完成后记录一条日志。"));
        assert!(!claims_execution("计划分三步：需求分析、开发、测试。"));
        assert!(!claims_execution("按这个计划完成后续两项工作。"));
        assert!(!claims_execution(
            "这段代码会打印 done 吗？不会，它只在导入失败时退出。"
        ));
    }

    #[test]
    fn cap_tool_output_under_cap_unchanged() {
        assert_eq!(cap_tool_output("hello", 30_000), "hello");
        // 恰好等于 cap 也不截
        assert_eq!(cap_tool_output(&"x".repeat(100), 100), "x".repeat(100));
    }

    #[test]
    fn cap_tool_output_keeps_head_and_tail() {
        let text = format!(
            "{}{}{}",
            "H".repeat(20_000),
            "M".repeat(20_000),
            "T".repeat(10_000)
        );
        let out = cap_tool_output(&text, 30_000);
        assert!(out.contains("已按回灌上限 30000 字节截断，原文 50000 字节"));
        // 说明行从 cap 预扣：budget = 30000 - 96 = 29904；尾部 min(6000, 5980) = 5980
        let budget = 30_000 - super::super::output::CAP_TOOL_NOTE_LEN_UPPER;
        let tail_keep = 6_000.min(budget / 5);
        let head_keep = budget - tail_keep;
        assert!(out.starts_with(&format!(
            "{}{}",
            "H".repeat(20_000),
            "M".repeat(head_keep - 20_000)
        )));
        assert!(out.ends_with(&"T".repeat(tail_keep)));
        // 中段被替身说明取代（头部只含 4K 个 M，连续 5K M 必来自被替身的中段）
        assert!(!out.contains(&"M".repeat(5_000)));
    }

    #[test]
    fn cap_tool_output_small_cap_degrades_tail() {
        // cap 装不下说明行（预扣上界 128 > cap）：budget 退化为 0，内容一字不剩，
        // 输出就是说明行本身——「cap 是 cap」的诚实形态
        let text = "A".repeat(1_000);
        let out = cap_tool_output(&text, 100);
        assert!(out.contains("已按回灌上限 100 字节截断"));
        assert!(!out.contains('A'), "说明行装不下时内容全无：{out}");
        // 中档 cap：预扣说明行后头部占大头，尾部退化为 budget/5
        let cap = 200;
        let budget = cap - super::super::output::CAP_TOOL_NOTE_LEN_UPPER; // 72
        let tail_keep = 6_000.min(budget / 5).min(1_000 / 2); // 14
        let head_keep = budget - tail_keep; // 58
        let out2 = cap_tool_output(&text, cap);
        assert!(out2.contains("已按回灌上限 200 字节截断"));
        assert!(
            out2.starts_with(&"A".repeat(head_keep)),
            "头部按预扣后预算保留 {head_keep} 字节：{out2}"
        );
    }

    #[test]
    fn cap_tool_output_counts_bytes_not_chars() {
        // 中文 3 字节/字：50 个汉字 = 150 字节，cap 145 预扣说明行后 budget 17：
        // 头部 14 字节回退边界 = 4 个汉字、尾部 3 字节前进边界 = 1 个汉字。
        // 若按字符数扣，头部会是 14 个汉字 = 42 字节，远超预算。
        let text = "中".repeat(50);
        let out = cap_tool_output(&text, 145);
        assert!(out.contains("原文 150 字节"));
        assert!(out.starts_with(&"中".repeat(4)), "头部应保留 4 个汉字");
        assert!(out.ends_with("中"), "尾部应保留 1 个汉字");
    }

    #[test]
    fn cap_tool_output_never_splits_a_multibyte_char() {
        // 切点落在汉字中间时必须回退到字符边界——String 切片切出半个 UTF-8 字符
        // 不是「乱码」，是 panic：整条工具调用直接崩。所以每个 cap 都要试一遍。
        let text = "中".repeat(50);
        for cap in 1..=150 {
            let out = cap_tool_output(&text, cap); // 不 panic 即为一半的通过条件
            let head: String = out.chars().take_while(|c| *c == '中').collect();
            assert_eq!(
                head.len() % 3,
                0,
                "cap={cap} 头部字节数不是 3 的倍数，说明切进了半个汉字"
            );
        }
    }

    #[test]
    fn effective_cap_is_per_tool_budget_when_tighter() {
        // run_python 的 per-tool 预算 8192 比全局 30_000 紧 → 取 8192
        assert_eq!(effective_output_cap("run_python", 30_000), 8_192);
    }

    #[test]
    fn effective_cap_falls_back_to_global_when_budget_is_looser() {
        // read_text_file 的 per-tool 预算 65536 比全局小 → 全局常量兜底（常量收紧
        // 后长输出工具也不得突破）
        assert_eq!(effective_output_cap("read_text_file", 30_000), 30_000);
        // 不在注册表里的名字（MCP 挂载工具）也走全局
        assert_eq!(effective_output_cap("mcp_unknown", 30_000), 30_000);
    }

    /// 文档类输出（技能正文）不受全局 cap 压制：截掉它不是省上下文，是删任务。
    ///
    /// 实测：57KB 技能正文按 8KB 头尾节选后 86% 丢失，「工作流程（七步法）」
    /// 整节落在丢失的中段，模型不知道流程怎么走 → 自己去 grep 找标题 →
    /// 工具用错 → 技能判死 → 整个回合结束。
    #[test]
    fn effective_cap_keeps_document_output_whole() {
        // per-tool 预算提到全局 cap 常量（字节口径下中文正文可达 ~150KB）
        let per_tool = crate::bot::constants::TOOL_OUTPUT_BYTES;
        assert_eq!(effective_output_cap("use_skill", 30_000), per_tool);
        // 即便全局 cap 调得很小，文档类仍按自己的预算走
        assert_eq!(effective_output_cap("use_skill", 1_000), per_tool);
    }

    /// 行为面：全局 cap 很小也不会把长技能正文转存/节选——整段原样回灌。
    #[tokio::test]
    async fn use_skill_long_body_bypasses_global_cap_without_spill() {
        let app = tauri::test::mock_app();
        let body = "流程章节".repeat(2000);
        assert!(
            body.len() > 1_000 && body.len() < 65_536,
            "正文要大于全局 cap、小于 per-tool 预算：{}",
            body.len()
        );
        let out = apply_output_cap(app.handle(), Some(1_000), "use_skill", body.clone()).await;
        assert_eq!(out, body, "文档类工具不得按全局 cap 转存或节选");
    }

    /// 恰好等于 cap 的输出不得转存：边界是严格大于。等号判成超限会把
    /// 正好压线的输出白白转存一次（多一次 IO + 节选换指针）。
    #[tokio::test]
    async fn mutant_m5_preview_exact_cap_output_is_not_spilled() {
        let _g = crate::overflow::OVERFLOW_TEST_LOCK.lock().await;
        let app = tauri::test::mock_app();
        let root = crate::overflow::root(app.handle());
        let _ = std::fs::remove_dir_all(&root);
        // run_python 的 per-tool 预算 8192（与 effective_cap 既有断言同锚点）
        let exact = "A".repeat(8_192);
        let out = apply_output_cap(app.handle(), Some(30_000), "run_python", exact.clone()).await;
        assert_eq!(out, exact, "恰等于 cap 的输出必须原样回灌，不得转存");

        let over: String =
            apply_output_cap(app.handle(), Some(30_000), "run_python", "B".repeat(8_193)).await;
        assert!(
            over.contains("已**完整**转存到本地文件"),
            "超 cap 一个字节的输出必须换成指针：{}",
            over.chars().take(60).collect::<String>()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 转存失败兜底不得返回空：溢出目录建不出来时退回纯头尾截断——
    /// 结果凭空消失等于这轮工具白跑。把溢出根占成文件即可让 spill 失败。
    #[tokio::test]
    async fn mutant_m6_preview_spill_failure_fallback_is_never_empty() {
        let _g = crate::overflow::OVERFLOW_TEST_LOCK.lock().await;
        let app = tauri::test::mock_app();
        let root = crate::overflow::root(app.handle());
        let _ = std::fs::remove_dir_all(&root);
        if let Some(parent) = root.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&root, "占位文件：让 spill 的 create_dir_all 失败").unwrap();
        let out =
            apply_output_cap(app.handle(), Some(30_000), "run_python", "A".repeat(8_193)).await;
        assert!(!out.is_empty(), "兜底路径必须保留节选，不得返回空串");
        assert!(
            out.contains("已按回灌上限 8192 字节截断"),
            "兜底走纯头尾截断形态：{}",
            out.chars().take(60).collect::<String>()
        );
        assert!(out.starts_with("AAAA"), "头部节选必须在场");
        std::fs::remove_file(&root).unwrap();
    }

    #[test]
    fn preview_keeps_head_tail_and_notice_within_cap() {
        let text: String = "A".repeat(20_000);
        let notice = "指针";
        let out = preview_with_pointer(&text, notice, 8_192);
        // 指针 6 字节 + 分隔 4 字节，剩余 8182 字节对半分 = 4091
        assert!(out.starts_with(&"A".repeat(4_091)), "头部应保留约一半预算");
        assert!(out.ends_with(&"A".repeat(4_091)), "尾部应保留约一半预算");
        assert!(out.contains("指针"), "指针必须在场");
        // 头尾对半分掉剩下的预算；真不变量是「不超过」
        assert!(out.len() <= 8_192, "节选总长 {} 超出 cap", out.len());
    }

    #[test]
    fn preview_survives_notice_longer_than_cap() {
        // 路径长到吃掉整个 cap 时不得 panic，也不得把正文整个挤没成空
        let text = "A".repeat(5_000);
        let notice = "N".repeat(20_000);
        let out = preview_with_pointer(&text, &notice, 1_000);
        assert!(out.contains(&"N".repeat(100)), "指针仍应完整在场");
    }

    #[test]
    fn preview_never_splits_a_multibyte_char() {
        // 节选路径同样按字节切：切点落在汉字中间会 panic，不是乱码
        let text = "中".repeat(5_000);
        let notice = "指针";
        for cap in 1..=3_000 {
            let out = preview_with_pointer(&text, notice, cap); // 不 panic 即通过
            let head: String = out.chars().take_while(|c| *c == '中').collect();
            assert_eq!(head.len() % 3, 0, "cap={cap} 头部切进了半个汉字");
        }
    }

    #[test]
    fn mutating_tools_cover_task_and_file_writes() {
        // 守卫白名单与工具分发保持一致的关键几个
        for t in [
            "delete_task",
            "add_subtask",
            "toggle_subtask",
            "complete_task",
            "edit_task",
            "create_task",
            "link_file_to_task",
        ] {
            assert!(MUTATING_TOOLS().contains(&t), "{t} 应算变更类工具");
        }
        // 纯查询工具不算变更
        for t in [
            "list_tasks",
            "search_tasks",
            "query_single_task",
            "web_search",
            "fetch_url",
        ] {
            assert!(!MUTATING_TOOLS().contains(&t), "{t} 不应算变更类工具");
        }
    }

    // ── mutation_done 按执行结果置位 ──

    /// 构造一个只带 status 的 ToolResult（mutation_succeeded 不看文本了）
    fn tr(status: crate::bot::registry::ToolStatus) -> crate::bot::registry::ToolResult {
        crate::bot::registry::ToolResult {
            text: String::new(),
            refs: Vec::new(),
            status,
            images: Vec::new(),
            file_changes: Vec::new(),
            card: None,
            inline_images: None,
        }
    }

    #[test]
    fn mutation_succeeded_true_on_real_success() {
        use crate::bot::registry::ToolStatus;
        for name in ["complete_task", "link_file_to_task", "create_word"] {
            assert!(
                mutation_succeeded(name, &tr(ToolStatus::Ok)),
                "{name} 成功落库应算动过手"
            );
            // 带告警的成功也算动过手（做成了，只是有提示）
            assert!(
                mutation_succeeded(name, &tr(ToolStatus::Warn)),
                "{name} 带告警的成功仍算动过手"
            );
        }
    }

    #[test]
    fn mutation_succeeded_false_on_denied_and_error() {
        use crate::bot::registry::ToolStatus;
        // 门禁拦截 / 用户拒绝 / 预算触顶 / 白名单外 —— 工具根本没执行
        assert!(!mutation_succeeded(
            "link_file_to_task",
            &tr(ToolStatus::Denied)
        ));
        // 执行报错（落库失败、磁盘只读等）
        assert!(!mutation_succeeded("create_task", &tr(ToolStatus::Error)));
    }

    #[test]
    fn mutation_succeeded_false_for_readonly_tools() {
        use crate::bot::registry::ToolStatus;
        // 只读工具即使成功也不算变更
        assert!(!mutation_succeeded("list_tasks", &tr(ToolStatus::Ok)));
    }

    /// 变更声称守卫：跑过「能改状态但核验不了凭证」的工具后，如实汇报
    /// 不该被判成凭空汇报。
    ///
    /// 典型误伤：模型用 run_python 写完文件，如实说「已写入 /tmp/a.csv」
    /// ——「已写入」命中 write_file 的声称话术，但 run_python 不在变更类
    /// 工具里，mutation_done 是假的 → 守卫把终稿推回让模型重跑，副作用
    /// 翻倍，末尾还挂一条「这句没有对应凭证」的更正。
    #[test]
    fn claim_mutation_does_not_fire_after_unverifiable_tool_ran() {
        let text = "已写入 /tmp/a.csv";
        assert!(
            claims_mutation(text),
            "「已写入」确实是变更声称话术（对照组）"
        );
        assert!(
            claim_mutation_fires(false, false, text),
            "什么都没动过却声称写入 → 该拦"
        );
        assert!(
            !claim_mutation_fires(false, true, text),
            "run_python 写过盘 → 「没凭证」推不出「没动手」，不该拦"
        );
        // 变更类工具成功过 → 同样不该拦
        assert!(!claim_mutation_fires(true, false, text));
    }

    /// 守卫仍要拦得住真正的凭空汇报：不可核验工具没跑过时照拦。
    #[test]
    fn claim_mutation_still_fires_without_any_receipt() {
        assert!(claim_mutation_fires(false, false, "已把任务移至回收站"));
        // 没有变更声称 → 不拦
        assert!(!claim_mutation_fires(false, false, "今天天气不错"));
    }
}

#[cfg(test)]
mod stop_guard_tests {
    use super::*;

    /// `/stop` 必须覆盖主循环里两处长 await：
    /// - 终稿自检的侧调（`sidecall_yn` → `summarize_http`，单次最多 60s）；
    /// - 重规划（`replan`，单次最多 60s）。
    ///
    /// 两处都不看停止信号时，用户点了停止后 UI 仍停在「收尾中」最长两分钟，
    /// 看着像停止失灵。
    ///
    /// 这两处在主循环深处，行为级验证得用 mock server 跑完整轮次、并在恰当
    /// 的时机置位停止——成本远高于收益，故扫源码钉住「调用点之前有 stop
    /// 检查，且检查与调用之间没有别的 await」。
    #[test]
    fn stop_guards_the_two_long_awaits() {
        for (what, file_needle, call_needle) in [
            (
                "终稿自检侧调",
                "FINAL_SELFCHECK_PROMPT.replace(\"{snippet}\", &snippet)",
                "sidecall_yn(",
            ),
            (
                "重规划",
                "replan(snapshot, reason).await",
                "replan(snapshot, reason).await",
            ),
        ] {
            // 按调用点定位所在文件再扫——stop 检查与调用点的邻接关系只在
            // 同一个文件里成立，跨文件拼接会让邻接断言失去意义。
            let src = prod_file_with(file_needle);
            let idx = src
                .find(call_needle)
                .unwrap_or_else(|| panic!("应能找到{what}的调用点"));
            // 在整段前缀里找最后一次 stop 检查（rfind 返回的一定是字符边界，
            // 按字节切窗口会切在多字节字符中间）
            let last_stop = src[..idx]
                .rfind("stop.stopped()")
                .unwrap_or_else(|| panic!("{what}之前必须有 stop 检查（否则 /stop 后还能烧 60s）"));
            assert!(
                idx - last_stop <= 4000,
                "{what}的 stop 检查离调用点太远（{} 字节），中间可能夹着别的 await",
                idx - last_stop
            );
            let between = &src[last_stop..idx];
            assert!(
                !between.contains(".await"),
                "{what}的 stop 检查与调用点之间不得夹着别的 await（检查会形同虚设）"
            );
        }
    }
}

#[cfg(test)]
mod rounds_fuse_tests {
    use super::*;

    /// 轮数熔断的出口必须带回熔断前的正文，且标记可被子任务侧识别。
    ///
    /// 回归背景：子任务撞满 20 轮时熔断走裸 Err，连同最后一轮 streamed 正文一起
    /// 丢弃，子任务侧收不到收尾 JSON → result_json 写 NULL → 父 agent 回灌拿不到
    /// summary，只能从零重跑（设计 §6「部分结果不丢弃」当时没兑现）。
    #[test]
    fn rounds_fuse_message_keeps_partial_text() {
        let msg = rounds_fuse_message("已查到 det.onnx / rec.onnx 在 pp-ocr-v6/ 下", "", 20);
        assert!(
            msg.contains("已查到 det.onnx"),
            "熔断必须保住熔断前正文：{msg}"
        );
        assert!(
            msg.contains(ROUNDS_FUSE_MARKER),
            "熔断正文须带子任务侧识别的标记：{msg}"
        );
        assert!(msg.contains("20 轮上限"), "熔断消息应带上限值：{msg}");
        // 子任务侧按 rounds 标记判 max_turns，所以单轮 Function 熔断的正文绝不能
        // 带这个标记——否则「工具调用超限」会被误报成「轮数超限」。
        assert!(
            !fuse_message("x", "", 100).contains(ROUNDS_FUSE_MARKER),
            "单轮 Function 熔断不得带轮数标记"
        );
    }

    /// 轮数软警告阈值与单轮软警告同口径：小 cap 不塌成 0，且留得出收尾轮次。
    #[test]
    fn rounds_warn_threshold_leaves_room_to_finish() {
        let at =
            |max_rounds: usize| (max_rounds * 7 / 10).clamp(1, max_rounds.saturating_sub(1).max(1));
        // 子 agent 典型预算 20 → 第 14 轮起提醒，剩 6 轮够写收尾 JSON
        assert_eq!(at(20), 14);
        assert!(at(20) < 20, "阈值必须早于熔断，否则预警没有意义");
        // 小 cap 整除塌到 0 时钳回 1（否则提示变成「已进行 0 轮」）；max_rounds=3
        // 的 7/10 是 2，留 1 轮收尾——阈值贴着熔断正是小预算的固有代价
        assert_eq!(at(3), 2);
        assert_eq!(at(1), 1);
        // 主聊天默认 50 同样留 15 轮
        assert_eq!(at(50), 35);
    }

    /// 「轮」的口径必须由循环自报，不能数 `llm.request` 事件。
    ///
    /// 回归背景：一轮里可能网络重试、可能撞 max_tokens 自动续写、可能补终稿自检，
    /// 数事件必然把上报轮数算大——上报值与真正约束循环的 max_rounds 对不上，
    /// trace 里的 turns 就成了「请求数」而非「轮数」。
    #[test]
    fn turn_count_is_rounds_not_llm_requests() {
        // 口径契约：LoopTrace 同时带轮数与请求数两个字段，二者不可复用同一来源。
        let t = LoopTrace::default();
        assert_eq!(t.turn_count, 0);
        assert_eq!(t.request_count, 0);
        // 审计闭包只给请求数加一（数据源是 llm.request 事件）；
        // 轮数由 core 的 on_round 单独写。测试锚定这条分工：请求数归请求数、
        // 轮数归轮数，谁把两者混起来就是回归。
        let src = prod_src();
        assert!(
            src.contains("if event == \"llm.request\"")
                && src.contains("request_for_audit.fetch_add"),
            "请求数仍应数 llm.request 事件"
        );
        assert!(
            src.contains("turn_count: rounds_used.load"),
            "turn_count 必须来自 rounds_used（循环自报轮数），不得回到数请求事件"
        );
        assert!(
            src.contains("request_count: request_count.load"),
            "请求数应单独落在 request_count 字段"
        );
    }

    #[test]
    fn skill_frontmatter_max_rounds_only_tightens() {
        // Skill frontmatter 声明 max_rounds: 25（比配置紧）→ 生效 25；
        // 声明得比配置宽 → 不许抬高（frontmatter 是任务画像不是权限）。
        let meta = crate::bot_skills::parse_meta(
            "---\nname: minimax-docx\nmax_rounds: 25\n---\n# body\n",
            "minimax-docx",
        );
        assert_eq!(meta.max_rounds, Some(25));
        assert_eq!(resolve_max_rounds(meta.max_rounds, 50), 25);
        assert_eq!(resolve_max_rounds(meta.max_rounds, 20), 20);
    }

    #[test]
    fn skill_without_max_rounds_falls_back_to_config_default() {
        // 现有 Skill 未声明 max_rounds → None → fallback = 配置解析值（这里传内置默认）
        let meta = crate::bot_skills::parse_meta("---\nname: x\ndescription: d\n---\nbody\n", "x");
        assert_eq!(meta.max_rounds, None);
        assert_eq!(
            resolve_max_rounds(meta.max_rounds, crate::bot::constants::MAX_ROUNDS as usize),
            crate::bot::constants::MAX_ROUNDS as usize
        );
    }

    #[test]
    fn fuse_trips_at_cap_boundary() {
        // 安全网常量实际生效：模拟主循环计数，
        // 构造 401 个 tool_calls → 第 401 次触发熔断（共享工具安全网 400）
        let cap = MAX_FUNCTION_CALLS as usize;
        assert_eq!(cap, 400);
        let mut calls = 0usize;
        let mut fused_msg: Option<String> = None;
        for _ in 0..cap + 1 {
            calls += 1;
            if should_fuse(calls, cap) {
                fused_msg = Some(fuse_message("前文", "", cap));
                break;
            }
        }
        let msg = fused_msg.expect("cap+1 次 Function 调用内必须触发熔断");
        assert!(msg.contains("⏹ 已熔断"), "熔断消息应含「⏹ 已熔断」：{msg}");
        assert!(msg.contains("400 次上限"), "熔断消息应带上限值：{msg}");
        // eval / 测试注入的覆盖值同样走这条派生链（cap=30 → 第 31 次熔断）
        // 边界：默认 400 时第 400 次放行、第 401 次熔断
        assert!(!should_fuse(400, cap));
        assert!(should_fuse(401, cap));
        let fused = (1..=31).any(|n| should_fuse(n, 30));
        assert!(fused, "cap=30 时第 31 次必须熔断");
        // 边界：第 50 次放行，第 51 次熔断
        assert!(!should_fuse(50, 50));
        assert!(should_fuse(51, 50));
    }

    /// 熔断上限只在一处钳：上游传进来的越界值必须由派生链末端收口。
    ///
    /// 钳位曾同时存在于薄壳（组装 deps 时）与 core 派生链末端，两份边界改一处
    /// 漏一处不会有任何编译或测试信号。抽成 fuse_cap_for 后，薄壳原样透传
    /// （9999 进来，末端才钳），本测试钉住这条契约。
    #[test]
    fn fuse_cap_clamps_at_the_only_consumer() {
        let cap = MAX_FUNCTION_CALLS as usize;
        assert_eq!(fuse_cap_for(None), cap);
        assert_eq!(
            fuse_cap_for(Some(9_999)),
            cap,
            "上游未钳时，末端必须收口到上界"
        );
        assert_eq!(fuse_cap_for(Some(0)), 1, "0 次调用无意义，钳到 1");
        assert_eq!(fuse_cap_for(Some(30)), 30, "区间内原样放行");
        assert_eq!(fuse_cap_for(Some(usize::MAX)), cap);
        // 漂移守卫：同一条边界在本文件里只允许有一份。薄壳那份钳位被删掉后，
        // 生产代码里不应再出现 `clamp(1, 500)` 字面量——它是当年人手抄的副本，
        // 被绕过也不报错（单测直驱 core 时根本不经薄壳）。
        let production = prod_src();
        assert!(
            !production.contains("clamp(1, 500)"),
            "熔断上界不得在本文件内再存一份字面量副本（边界单源在 constants）"
        );
    }
}

/// L6 接线守卫：`post_turn` 钩子层必须真被模型循环调到，且排在
/// 「答案定稿」之后、「回灌与返回」之前。
///
/// 与 dispatch 里 L5 那条同款理由：注册表的行为测试验不到调用点是否存在。
/// 变异实测把模型循环里那段调用删掉（最终回复再也不过钩子）时，全仓测试
/// 照样全绿——所以这里钉「语句存在 + 两点相对位置」。
///
/// 扫描源是 prod_src()（门面 + 全部子模块的生产代码，不含测试文件）：
/// 拆分后生产调用分布在多个文件里，只扫门面会漏；而把测试文件也拼进来会让
/// 守卫自匹配——守卫要找的字符串字面量就在测试文件里，生产调用真被删掉后
/// find 仍会命中它，测试依旧绿，那才是真的假保证。
#[cfg(test)]
mod post_turn_layer_tests {
    use super::*;

    #[test]
    fn post_turn_layer_is_wired_after_answer_is_final() {
        let production = prod_src();
        assert_eq!(
            production.matches("run_post_turn(").count(),
            1,
            "生产代码里 post_turn 调用应恰好 1 处（多处说明接线分叉了）"
        );
        let hook = production
            .find("run_post_turn(")
            .expect("模型循环必须调用 post_turn 钩子层");
        let answer = production
            .find("let mut answer = if length_prefix.is_empty()")
            .expect("找不到答案定稿点");
        let ret = production
            .find("return Ok((answer, collected_refs, msgs));")
            .expect("找不到主出口");
        assert!(
            answer < hook,
            "钩子必须在答案定稿之后（改写的要是用户真会看到的那一份）"
        );
        assert!(hook < ret, "钩子必须在返回之前：否则改写不会到达用户");
        // 返回值必须被消费：run_post_turn 跑了却把结果丢掉，等于钩子改写
        // answer 之后的失败既没人看见也没人记，只钉调用存在是不够的
        let tail = &production[hook..];
        let consumed = tail
            .find("run.failures")
            .expect("run_post_turn 的返回值必须被读（至少 failures 列表）");
        let ret_after_hook = tail
            .find("return Ok((answer, collected_refs, msgs));")
            .expect("找不到主出口");
        assert!(
            consumed < ret_after_hook,
            "钩子失败的消费必须在返回之前，否则失败静默丢失"
        );
    }
}

/// 看门狗的 tool_in_flight 翻转挂在 shell emit 出口的事件名字符串比对上——
/// 事件名若重命名，标记静默失效（停滞判定在长工具执行期误杀）且无行为测试
/// 会红。守卫钉住两端：core 的事件字面量与 shell 的翻转分支。
#[test]
fn tool_in_flight_flip_tracks_event_names() {
    let core = prod_src();
    assert!(
        core.contains("\"bot-tool-running\"") && core.contains("\"bot-tool-done\""),
        "core 必须以这两个事件名发射（shell 的翻转按名字比对）"
    );
    let shell = include_str!("../shell.rs");
    assert!(
        shell.contains("if event == \"bot-tool-running\"")
            && shell.contains("set_subagent_tool_in_flight(session_id, true)")
            && shell.contains("else if event == \"bot-tool-done\"")
            && shell.contains("set_subagent_tool_in_flight(session_id, false)"),
        "shell emit 出口必须按事件名翻转 tool_in_flight——改名必须两侧同步"
    );
}

/// bot-tool-running/done 事件的入参/结果必须走 sink 面同源裁剪：
/// 这两个事件经 turn_record 聚合落 sqlite（bot_history 重启还原）且前端
/// 直接显示——URL 型工具的凭据段/查询串与结果里的「来源：」行/elicitation
/// 回声不得进持久化面（bot.log 审计行早已同口径，这是最后一块落库面）。
/// done 的 args 走 sink_args_full（URL 型裁剪、其余 500 字）：前端「展开
/// 可看入参」按 500 字渲染，不能被压到 80 字；running 的实时预览维持 80 字。
#[test]
fn tool_events_route_args_and_result_through_sink() {
    let core = prod_src();
    assert!(
        core.contains("\"args\": crate::bot::dispatch::sink_args_full(name, sink_args)"),
        "bot-tool-done 的 args 必须走 sink_args_full（URL 型裁剪，其余 500 字）"
    );
    assert!(
        core.contains("\"result\": crate::bot::dispatch::sink_result_text("),
        "bot-tool-done 的 result 必须走 sink_result_text"
    );
    assert!(
        core.contains("\"args_preview\": crate::bot::dispatch::sink_args_preview(name, sink_args)"),
        "bot-tool-running 的 args_preview 同口径（打断时以 running 行形态落库）"
    );
    assert!(
        core.contains("redact_voice_args(name, args)"),
        "语音会话的入参必须先经 redact_voice_args 再进工具事件"
    );
}

/// sink_args_full 与审计面同口径：URL 型工具裁剪（查询串/凭据段不进
/// 持久化面），其余工具 500 字截断——与 audit_args_for_log 行为一致。
#[test]
fn sink_args_full_keeps_url_redaction_and_500_char_detail() {
    let url_args = r#"{"url":"https://example.com/path?token=secret123"}"#;
    let url_out = crate::bot::dispatch::sink_args_full("http_request", url_args);
    assert!(
        !url_out.contains("secret123"),
        "URL 凭据段不得进持久化面：{url_out}"
    );
    let long = "x".repeat(600);
    let out = crate::bot::dispatch::sink_args_full("run_python", &long);
    assert_eq!(
        out.chars().count(),
        501,
        "非 URL 工具 500 字 + 省略号：{out}"
    );
    assert!(out.ends_with('…'));
    let short = crate::bot::dispatch::sink_args_full("run_python", "print(1)");
    assert_eq!(short, "print(1)", "短参数原样保留");
}

/// 熔断阶梯：三段式（90% 软告警 → 95% 收尾窗 → 收尾轮数用尽硬停）。
///
/// 阶梯按**预算占比**定义而非绝对次数——档位变化时阈值自动跟着走，
/// 写死绝对数会让「轻量档在 90 次就告警、深度档到 225 次才告警」这种
/// 尺度漂移。
#[cfg(test)]
mod fuse_ladder_tests {
    use super::*;
    use crate::bot::constants::{FUSE_SOFT_WARN_PCT, FUSE_WRAP_UP_PCT, WRAP_UP_ROUNDS};

    /// 阶梯阈值按占比派生：90% / 95%，且软告警必在收尾窗之前。
    #[test]
    fn ladder_thresholds_follow_budget_ratio() {
        // 常量折成局部变量再比——常量之间的比较是编译期常量表达式，
        // clippy 会判它「恒真断言」；钉不住的断言等于没钉。
        let soft_pct = FUSE_SOFT_WARN_PCT;
        let wrap_pct = FUSE_WRAP_UP_PCT;
        assert_eq!(soft_pct, 90);
        assert_eq!(wrap_pct, 95);
        assert!(
            soft_pct < wrap_pct,
            "软告警必须早于收尾窗：模型要有机会在窗口打开前就收尾"
        );
    }

    /// cap=100 时：第 90 次软告警、第 95 次开收尾窗、第 101 次硬熔断。
    ///
    /// 收尾窗的语义是「已达 95% 但还没到 100%」——那 5% 的额度留给模型
    /// 把结果写成产物。
    #[test]
    fn ladder_positions_on_a_100_call_cap() {
        let cap = 100usize;
        let soft = cap * FUSE_SOFT_WARN_PCT as usize / 100;
        let wrap = cap * FUSE_WRAP_UP_PCT as usize / 100;
        assert_eq!(soft, 90);
        assert_eq!(wrap, 95);
        assert!(soft < wrap);
        // 硬熔断在 cap+1
        assert!(!should_fuse(cap, cap));
        assert!(should_fuse(cap + 1, cap));
    }

    /// 小 cap 收敛：占比算出的阈值不能塌到 0（「已调用 0 个」是失真提示）。
    #[test]
    fn ladder_thresholds_never_collapse_to_zero() {
        for cap in 1..=20usize {
            let soft =
                (cap * FUSE_SOFT_WARN_PCT as usize / 100).clamp(1, cap.saturating_sub(1).max(1));
            let wrap =
                (cap * FUSE_WRAP_UP_PCT as usize / 100).clamp(1, cap.saturating_sub(1).max(1));
            assert!(soft >= 1, "cap={cap} 软告警阈值塌到 0");
            assert!(wrap >= 1, "cap={cap} 收尾窗阈值塌到 0");
        }
    }

    /// 收尾窗放行的工具：写产物类 + 读自己的任务卡。
    ///
    /// 白名单外的工具在窗口内一律拒绝——触顶后继续探索没有意义，
    /// 而「把已有发现写成产物」正是触顶后唯一该做的事。
    #[test]
    fn wrap_up_window_allows_only_write_tools() {
        use crate::bot::constants::WRAP_UP_TOOLS;
        for name in [
            "write_artifact_file",
            "write_file",
            "edit_file",
            "read_own_card",
        ] {
            assert!(WRAP_UP_TOOLS.contains(&name), "收尾窗必须放行 {name}");
        }
        for name in ["read_file", "grep_files", "web_search", "run_python"] {
            assert!(
                !WRAP_UP_TOOLS.contains(&name),
                "收尾窗不得放行探索类工具 {name}"
            );
        }
    }

    /// 收尾窗只计实际执行：窗内探索类调用被拒不计、写产物类放行也不计，
    /// 计数停在阈值上——窗口的出口是轮数，不是计数。
    ///
    /// 场景：预算 100 → 阈值 95；窗内连发 10 次读 + 5 次写，计数纹丝不动，
    /// 硬熔断（cap+1）在窗口里不可达。
    #[test]
    fn wrap_up_window_counts_only_executed_calls() {
        let cap = 100usize;
        let wrap_up_at = cap * FUSE_WRAP_UP_PCT as usize / 100;
        assert_eq!(wrap_up_at, 95);
        let mut counted = 0usize;
        for _ in 0..wrap_up_at {
            assert_eq!(
                gate_call(counted, wrap_up_at, false, "read_file"),
                CallGate::Counted
            );
            counted += 1;
        }
        for _ in 0..10 {
            assert_eq!(
                gate_call(counted, wrap_up_at, false, "read_file"),
                CallGate::WrapUpDenied,
                "窗内探索类调用必须拒绝"
            );
        }
        for tool in [
            "write_file",
            "edit_file",
            "write_artifact_file",
            "write_file",
            "read_own_card",
        ] {
            assert_eq!(
                gate_call(counted, wrap_up_at, false, tool),
                CallGate::WrapUpAllowed,
                "窗内写产物类调用必须放行：{tool}"
            );
        }
        assert_eq!(counted, wrap_up_at, "窗内无论拒还是放都不动计数");
        assert!(
            !should_fuse(counted, cap),
            "计数停在阈值上，硬熔断在窗口里不可达——出口只能是轮数"
        );
    }

    /// 轮数轴收尾窗：轮数进窗（rounds_in_wrap_up=true）后，即使工具计数远未达
    /// 阈值，探索类也拒绝、写产物类放行——两轴各自独立生效，谁先进窗谁说了算。
    /// 出口是 max_rounds 自然硬停（带正文），不走工具轴的三轮窗口出口。
    #[test]
    fn rounds_wrap_up_gates_independently_of_tool_count() {
        use crate::bot::constants::WRAP_UP_TOOLS;
        let counted = 10usize;
        let wrap_up_at = 95usize;
        assert_eq!(
            gate_call(counted, wrap_up_at, false, "read_file"),
            CallGate::Counted,
            "两轴都没进窗：正常计数执行"
        );
        assert_eq!(
            gate_call(counted, wrap_up_at, true, "read_file"),
            CallGate::WrapUpDenied,
            "轮数进窗、工具计数未达：探索类照拒"
        );
        for tool in WRAP_UP_TOOLS {
            assert_eq!(
                gate_call(counted, wrap_up_at, true, tool),
                CallGate::WrapUpAllowed,
                "轮数进窗后写产物类照放：{tool}"
            );
        }
    }

    /// 收尾窗出口：从进入那一轮起再跑 3 轮，第 4 轮硬停且带上已产正文。
    #[test]
    fn wrap_up_rounds_exhaust_after_three_more_rounds() {
        let rounds = WRAP_UP_ROUNDS;
        assert_eq!(rounds, 3);
        assert!(!wrap_up_rounds_exhausted(None, 999), "未进入收尾窗永不触发");
        let entered = Some(10usize);
        for round in 10..=13 {
            assert!(
                !wrap_up_rounds_exhausted(entered, round),
                "第 {round} 轮仍在收尾窗内"
            );
        }
        assert!(
            wrap_up_rounds_exhausted(entered, 14),
            "进入后第 4 轮必须硬停"
        );
        let msg = wrap_up_exhausted_message("已有正文", "");
        assert!(msg.starts_with("已有正文"), "硬停必须带上已产正文：{msg}");
        assert!(
            msg.contains(FUSE_MARKER),
            "硬停走熔断标记，下游按同一标记识别：{msg}"
        );
        assert!(msg.contains("收尾 3 轮用尽"), "{msg}");
    }

    /// 接线守卫：核心循环必须真的经由阶梯判定与轮数出口，而不是另写一份判据。
    ///
    /// 变异实测把 core 里 gate_call 那行换回手写比较、或把轮数出口删掉时，
    /// 上面两条纯函数测试照样全绿——它们验的是函数，验不到循环有没有调它。
    #[test]
    fn core_routes_every_call_through_the_ladder() {
        let production = prod_src();
        assert_eq!(
            production.matches("gate_call(").count(),
            2,
            "gate_call 应为定义 + 核心循环恰一处调用"
        );
        assert_eq!(
            production.matches("wrap_up_rounds_exhausted(").count(),
            2,
            "wrap_up_rounds_exhausted 应为定义 + 核心循环恰一处调用"
        );
        assert!(
            !production.contains("WRAP_UP_TOOLS.contains(&name"),
            "收尾窗白名单判据不得在核心循环里另写一份（单点在 gate_call）"
        );
    }
}

/// 终稿自检 verdict 消费与幻觉守卫的顺序锚点：verdict 答复必须先于守卫被消费，
/// 否则「N，我刚才说已创建了任务卡」这类带解释的自白会被守卫误判为谎报推回，
/// verdict 永不消费 → 下一轮正式答复被当 verdict 解析后还原旧快照，改口后的
/// 答复到不了用户。
#[cfg(test)]
mod final_selfcheck_verdict_order_tests {
    use super::*;
    use crate::bot_model_loop::finalize::consume_final_selfcheck_verdict;

    /// deps 与桩必须同作用域：ModelLoopDeps<'a> 持桩的引用，块表达式返回后
    /// 桩即悬垂——宏展开成一组 let 声明（桩 + deps），不做块表达式。
    macro_rules! make_deps {
        ($deps:ident, $emit:expr, $audit:expr) => {
            let skill_finish = |_: bool, _: &str| String::new();
            let no_skill_run = |_: Option<&str>| None;
            let on_round = |_: usize| {};
            let no_keywords: Vec<String> = Vec::new();
            let $deps = ModelLoopDeps {
                fuse_cap_override: None,
                emit: &$emit,
                audit: &$audit,
                skill_finish: &skill_finish,
                active_skill_run: &no_skill_run,
                conv_sidecar_dir: None,
                final_selfcheck_round_gap: Some(0),
                final_selfcheck_http: None,
                on_round: &on_round,
                turn_status: None,
                model_timing: None,
                deliverable_ready: None,
                repeat_ask: None,
                session_tools: None,
                guard_claim_keywords: &no_keywords,
                file_receipts: None,
            };
        };
    }

    /// 带解释的 N 答复按 N 分支处理：还原快照 + fail 审计 + ⚠️ emit，flag 收掉。
    #[test]
    fn verdict_with_explanation_consumes_as_n_before_guard() {
        let snapshot = "任务卡已经建好，编号 42。".to_string();
        let mut expecting = true;
        let mut snap = Some(snapshot.clone());
        let mut pending = true;
        let mut final_text = "N，我刚才说已创建了任务卡，但实际没建成功。".to_string();

        // 修复前顺序下守卫会对这段文本误判谎报——钉住根因本身
        assert!(
            crate::bot::registry::claims_mutation(&final_text),
            "前置自证：verdict 答复含变更声称词（旧顺序误判的根因）"
        );

        let emitted: std::sync::Arc<std::sync::Mutex<Vec<String>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = emitted.clone();
        let emit = move |ev: &str, _: serde_json::Value| {
            sink.lock().expect("锁不该中毒").push(ev.to_string());
        };
        let audits: std::sync::Arc<std::sync::Mutex<Vec<String>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let asink = audits.clone();
        let audit =
            move |_: crate::audit::AuditLevel, ev: &'static str, _: Vec<(&'static str, String)>| {
                asink.lock().expect("锁不该中毒").push(ev.to_string());
            };
        make_deps!(deps, emit, audit);
        consume_final_selfcheck_verdict(
            &mut expecting,
            &mut snap,
            &mut pending,
            &mut final_text,
            &deps,
        );

        assert!(
            !expecting,
            "verdict 必须被消费（flag 收掉，不再劫走后续答复）"
        );
        assert!(!pending, "悬着的问句同步收掉");
        assert!(snap.is_none(), "快照消费即清");
        assert_eq!(
            final_text,
            format!(
                "{snapshot}{}",
                crate::bot_model_loop::finalize::FINAL_SELFCHECK_WARN
            ),
            "final_text = 原答复 + ⚠️（模型改口前的那版已过守卫，警告追加其后）"
        );
        assert!(
            audits
                .lock()
                .expect("锁不该中毒")
                .iter()
                .any(|e| e == "final_selfcheck.fail"),
            "N 自白必须留 fail 审计"
        );
        assert!(
            emitted
                .lock()
                .expect("锁不该中毒")
                .iter()
                .any(|e| e == "bot-chat-delta"),
            "⚠️ 警告必须随流式 emit"
        );
    }

    /// 消费后的文本（还原快照）不再命中变更声称 → 守卫放行（新顺序链闭环）。
    #[test]
    fn consumed_text_passes_the_guard() {
        let snapshot = "任务卡已经建好，编号 42。".to_string();
        let mut expecting = true;
        let mut snap = Some(snapshot.clone());
        let mut pending = true;
        let mut final_text = "N，已创建。".to_string();
        let noop = |_: &str, _: serde_json::Value| {};
        let noop_audit =
            |_: crate::audit::AuditLevel, _: &'static str, _: Vec<(&'static str, String)>| {};
        make_deps!(deps, noop, noop_audit);
        consume_final_selfcheck_verdict(
            &mut expecting,
            &mut snap,
            &mut pending,
            &mut final_text,
            &deps,
        );
        assert!(
            !crate::bot::registry::claims_mutation(&final_text),
            "消费后的 final_text 是当初已过守卫的原答复，守卫必须放行"
        );
    }

    /// Y 答复照旧还原原文，无 fail 审计。
    #[test]
    fn verdict_y_restores_snapshot_without_fail_audit() {
        let snapshot = "任务卡已经建好，编号 42。".to_string();
        let mut expecting = true;
        let mut snap = Some(snapshot.clone());
        let mut pending = true;
        let mut final_text = "Y".to_string();
        let noop = |_: &str, _: serde_json::Value| {};
        let audits: std::sync::Arc<std::sync::Mutex<Vec<String>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let asink = audits.clone();
        let audit =
            move |_: crate::audit::AuditLevel, ev: &'static str, _: Vec<(&'static str, String)>| {
                asink.lock().expect("锁不该中毒").push(ev.to_string());
            };
        make_deps!(deps, noop, audit);
        consume_final_selfcheck_verdict(
            &mut expecting,
            &mut snap,
            &mut pending,
            &mut final_text,
            &deps,
        );
        assert_eq!(final_text, snapshot);
        assert!(!expecting);
        assert!(
            !audits
                .lock()
                .expect("锁不该中毒")
                .iter()
                .any(|e| e == "final_selfcheck.fail"),
            "Y 是常态路径，不写 fail 审计"
        );
    }

    /// 非 verdict 轮（flag 已 false）：纯 no-op，不碰 final_text。
    #[test]
    fn non_verdict_round_is_noop() {
        let mut expecting = false;
        let mut snap = None;
        let mut pending = false;
        let mut final_text = "正常答复，已创建任务卡。".to_string();
        let before = final_text.clone();
        let noop = |_: &str, _: serde_json::Value| {};
        let noop_audit =
            |_: crate::audit::AuditLevel, _: &'static str, _: Vec<(&'static str, String)>| {};
        make_deps!(deps, noop, noop_audit);
        consume_final_selfcheck_verdict(
            &mut expecting,
            &mut snap,
            &mut pending,
            &mut final_text,
            &deps,
        );
        assert_eq!(final_text, before, "非 verdict 轮不得改写终稿");
        assert!(!expecting);
    }
}
