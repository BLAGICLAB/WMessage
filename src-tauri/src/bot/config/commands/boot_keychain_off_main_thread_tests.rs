#[test]
fn get_config_reads_keyring_inside_spawn_blocking() {
    let src = include_str!("../commands.rs");
    let body = src
        .split_once("pub async fn bot_get_config(")
        .expect("bot_get_config 应存在")
        .1
        .split_once("fn bot_set_active_model(")
        .expect("下一个函数应存在")
        .0;
    assert!(
        body.contains("spawn_blocking"),
        "钥匙串读必须走 spawn_blocking（主线程读 → 弹窗等授权时白屏）"
    );
    // 命令体里不出现裸的钥匙串查询（否则等于把阻塞搬回主线程）
    assert!(
        !body.contains("keyring::has_api_key()"),
        "命令体不得裸调钥匙串查询——统一走 read_key_status_blocking \
             （它必须在 blocking 线程上跑）"
    );
    // 闭包区间：起点 = spawn_blocking({，终点 = 闭包收尾 })
    let open_at = body
        .find("spawn_blocking({")
        .expect("应有 spawn_blocking 闭包");
    let close_at = body[open_at..]
        .find("})")
        .map(|i| i + open_at)
        .expect("闭包应有收尾");
    for call in ["read_key_status_blocking()", "io::load_config(&app)"] {
        let at = body.find(call).unwrap_or_else(|| panic!("应包含 {call}"));
        assert!(
            at > open_at && at < close_at,
            "{call} 必须在 spawn_blocking 闭包内（闭包外 = 阻塞主线程 → 白屏）"
        );
    }
}

/// 命令层不得**直调**同步版钥匙串 API——那些会在主线程上等授权弹窗
/// （点「保存 API Key」时整个应用无响应）。一律走 `*_off_main` 包装
/// （keyring.rs 里已注明必须在 blocking 线程上跑）。
#[test]
fn commands_do_not_call_sync_keyring_api_directly() {
    // 只扫生产代码段（测试模块在文件尾）——否则本守卫会匹配到自己的字面量
    let src = include_str!("../commands.rs");
    let prod = src.split_once("#[cfg(test)]").expect("文件应有测试模块").0;
    // 允许出现在「read_key_status_blocking」内部的那几处（它在 blocking 线程上跑）
    let blocking_fn = prod
        .split_once("fn read_key_status_blocking(")
        .expect("应有 read_key_status_blocking")
        .1
        .split_once("\n}\n")
        .expect("函数体应有边界")
        .0;
    let outside: String = prod.replace(blocking_fn, "");
    for call in [
        "keyring::write_api_key(",
        "keyring::write_vendor_key(",
        "keyring::delete_vendor_key(",
        "keyring::write_search_key(",
        "keyring::read_vendor_key(",
        "keyring::has_vendor_key(",
    ] {
        assert!(
            !outside.contains(call),
            "命令层不得直调 {call}——主线程等授权弹窗会冻住界面；\
                 走对应的 *_off_main 包装"
        );
    }
}
