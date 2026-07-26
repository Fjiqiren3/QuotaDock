#![allow(clippy::unwrap_used, clippy::expect_used)]

//! 厂商适配器契约测试。
//!
//! 直接消费仓库根目录的 `fixtures/`，与 `tools/phase0-probe/providers.test.mjs`
//! 的 31 项断言逐条对应。两边测同一批 fixture，因此任何一边的行为漂移都会
//! 立刻暴露。
//!
//! 这是 PROJECT_PLAN.md §13 阶段 B 的核心退出标准：
//! **所有 fixture 能得到预期数据或结构化错误。**

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use quota_core::{BalanceKind, Currency, ErrorCategory, ProviderId, SnapshotStatus};
use quota_providers::{deepseek, kimi, zhipu, Provider, RawResponse};

fn fixture(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel);
    fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("读取 fixture {} 失败: {e}", path.display()))
}

fn res(rel: &str, status: u16) -> RawResponse {
    RawResponse::new(status, fixture(rel))
}

// ---------------------------------------------------------------------------
// 错误态：全部来自实测 fixture
// ---------------------------------------------------------------------------

#[test]
fn deepseek_无效凭据归类为凭据错误() {
    let err = deepseek::classify(&res("deepseek/error-invalid-key.json", 401)).unwrap_err();
    assert_eq!(err.category, ErrorCategory::InvalidCredential);
    assert_eq!(
        err.message_params.get("detail").map(String::as_str),
        Some("authentication_error")
    );
}

#[test]
fn deepseek_缺头部返回纯文本时仍归类为凭据错误() {
    // §14.1 明确要求：不得把它归为「接口结构变化」。
    let raw = res("deepseek/error-missing-auth.txt", 401);
    assert!(raw.json().is_none(), "前提：这份 fixture 确实不是合法 JSON");

    let err = deepseek::classify(&raw).unwrap_err();
    assert_eq!(
        err.category,
        ErrorCategory::InvalidCredential,
        "状态码必须优先于响应体解析结果"
    );
    assert!(err.needs_user_action());
    assert!(!err.should_backoff(), "凭据问题反复重试只会浪费配额");
}

#[test]
fn 智谱无效凭据虽为http200仍归类为凭据错误() {
    // 这条测试的存在意义就是防止有人把判断写回 HTTP 状态码。
    for site in ["cn", "global"] {
        let raw = res(&format!("zhipu/error-invalid-key-{site}.json"), 200);
        assert_eq!(raw.status, Some(200), "{site}：前提是状态码为 200");

        let err = zhipu::classify(&raw).unwrap_err();
        assert_eq!(
            err.category,
            ErrorCategory::InvalidCredential,
            "{site}：HTTP 200 不得被当作成功"
        );
    }
}

#[test]
fn 智谱缺头部与凭据无效可区分() {
    for site in ["cn", "global"] {
        let err = zhipu::classify(&res(&format!("zhipu/error-missing-auth-{site}.json"), 200))
            .unwrap_err();
        assert_eq!(
            err.category,
            ErrorCategory::NotConfigured,
            "{site}：1001 与 401 必须区分，用户要看到不同的建议操作"
        );
    }
}

#[test]
fn 智谱两站点msg文案不同故不得解析msg判断语义() {
    let cn: serde_json::Value =
        serde_json::from_str(&fixture("zhipu/error-invalid-key-cn.json")).unwrap();
    let global: serde_json::Value =
        serde_json::from_str(&fixture("zhipu/error-invalid-key-global.json")).unwrap();

    assert_eq!(cn["code"], global["code"], "两站点的 code 相同");
    assert_ne!(
        cn["msg"], global["msg"],
        "两站点的 msg 不同（本地化），只能依据 code"
    );
}

#[test]
fn kimi_两种错误体形态都归类为凭据错误() {
    let invalid = kimi::classify(&res("kimi/error-invalid-token.json", 401)).unwrap_err();
    assert_eq!(invalid.category, ErrorCategory::InvalidCredential);

    let missing = kimi::classify(&res("kimi/error-missing-auth.json", 401)).unwrap_err();
    assert_eq!(missing.category, ErrorCategory::InvalidCredential);
    assert_eq!(
        missing.message_params.get("detail").map(String::as_str),
        Some("invalid_authentication_error")
    );
}

#[test]
fn 两种鉴权失败通道的诊断码必须可区分() {
    // 诊断码是给排障用的。两条不同的失败路径压成同一个码，
    // 用户反馈时就无从判断走的是哪一条。
    let ds_json = deepseek::classify(&res("deepseek/error-invalid-key.json", 401)).unwrap_err();
    let ds_text = deepseek::classify(&res("deepseek/error-missing-auth.txt", 401)).unwrap_err();
    assert_ne!(
        ds_json.diagnostic_code, ds_text.diagnostic_code,
        "DeepSeek 的 JSON 与纯文本两条通道必须可区分"
    );

    let k_service = kimi::classify(&res("kimi/error-invalid-token.json", 401)).unwrap_err();
    let k_gateway = kimi::classify(&res("kimi/error-missing-auth.json", 401)).unwrap_err();
    assert_ne!(
        k_service.diagnostic_code, k_gateway.diagnostic_code,
        "Kimi 的服务端与网关两种错误体形态必须可区分"
    );

    // 但用户看到的分类与文案键相同——排障信息的粒度不该泄漏到用户界面。
    assert_eq!(ds_json.category, ds_text.category);
    assert_eq!(ds_json.message_key, ds_text.message_key);
    assert_eq!(k_service.category, k_gateway.category);
}

#[test]
fn kimi与智谱的code类型不同不能共用错误结构() {
    let k: serde_json::Value =
        serde_json::from_str(&fixture("kimi/error-invalid-token.json")).unwrap();
    let z: serde_json::Value =
        serde_json::from_str(&fixture("zhipu/error-invalid-key-cn.json")).unwrap();

    assert!(k["code"].is_string(), "Kimi 的 code 是字符串");
    assert!(z["code"].is_number(), "智谱的 code 是数字");
}

#[test]
fn 三家都把传输失败与鉴权失败分开() {
    let dead = RawResponse::transport_error("连接被拒绝");
    for (name, err) in [
        ("deepseek", deepseek::classify(&dead).unwrap_err()),
        ("zhipu", zhipu::classify(&dead).unwrap_err()),
        ("kimi", kimi::classify(&dead).unwrap_err()),
    ] {
        assert_eq!(
            err.category,
            ErrorCategory::Network,
            "{name}：网络问题不得报成鉴权问题"
        );
        assert!(err.should_backoff(), "{name}：网络错误应参与退避");
    }
}

// ---------------------------------------------------------------------------
// 成功路径
// ---------------------------------------------------------------------------

#[test]
fn deepseek_成功响应解析出余额且金额为十进制() {
    let snap = deepseek::DeepSeek
        .parse(&res("deepseek/success.json", 200))
        .unwrap();

    assert_eq!(snap.provider_id, ProviderId::DeepSeek);
    assert_eq!(snap.status, SnapshotStatus::Ok);
    assert!(snap.quotas.is_empty(), "该接口不提供窗口额度，空是正常状态");

    let b = deepseek::preferred(&snap.balances).expect("应有余额");
    assert_eq!(b.currency, Currency::Cny);

    let total = b.item(BalanceKind::Total).expect("应有总额").amount;
    let granted = b.item(BalanceKind::Granted).expect("应有赠金").amount;
    let topped = b.item(BalanceKind::ToppedUp).expect("应有充值").amount;

    // fixture 的规范值刻意保住了这条不变量，用来查出把三者搞混的 bug。
    assert_eq!(granted + topped, total, "总额 = 赠金 + 充值");
}

#[test]
fn deepseek_缺字段时不产生零值条目() {
    let snap = deepseek::DeepSeek
        .parse(&res("deepseek/missing-fields.json", 200))
        .unwrap();
    let b = deepseek::preferred(&snap.balances).expect("有 total 就应能解析");

    assert!(b.item(BalanceKind::Total).is_some());
    assert!(
        b.item(BalanceKind::Granted).is_none(),
        "缺字段必须表现为条目不存在，而不是金额为 0 的条目"
    );
    assert!(b.item(BalanceKind::ToppedUp).is_none());
}

#[test]
fn 智谱成功响应只取tokens_limit两个窗口() {
    let snap = zhipu::Zhipu {
        site: quota_core::Site::Cn,
    }
    .parse(&res("zhipu/success-cn.json", 200))
    .unwrap();

    assert_eq!(snap.provider_id, ProviderId::Zhipu);
    assert_eq!(snap.quotas.len(), 2, "三个条目中只有两个 TOKENS_LIMIT");
    assert!(snap.balances.is_empty(), "该接口不提供余额");

    let mut windows: Vec<u64> = snap
        .quotas
        .iter()
        .map(|q| q.window.duration.as_secs())
        .collect();
    windows.sort_unstable();
    assert_eq!(windows, vec![5 * 3600, 7 * 86_400], "5 小时与 1 周");
}

#[test]
fn 智谱五小时窗口没有重置时间() {
    // 实测发现的产品级约束：§5.1 承诺显示重置时间，但该窗口接口不提供。
    let snap = zhipu::Zhipu {
        site: quota_core::Site::Cn,
    }
    .parse(&res("zhipu/success-cn.json", 200))
    .unwrap();

    let short = snap
        .quotas
        .iter()
        .find(|q| q.window.duration == Duration::from_secs(5 * 3600))
        .expect("应有 5 小时窗口");
    let week = snap
        .quotas
        .iter()
        .find(|q| q.window.duration == Duration::from_secs(7 * 86_400))
        .expect("应有周窗口");

    assert!(short.reset_at.is_none(), "5 小时窗口不带 nextResetTime");
    assert!(week.reset_at.is_some(), "周窗口带 nextResetTime");
}

#[test]
fn 智谱空limits归类为配置不完整而非成功() {
    let raw = res("zhipu/empty-limits-cn.json", 200);
    let json: serde_json::Value = serde_json::from_str(&raw.body).unwrap();
    assert_eq!(
        json["success"],
        serde_json::json!(true),
        "前提：接口自称成功"
    );

    let err = zhipu::classify(&raw).unwrap_err();
    assert_eq!(
        err.category,
        ErrorCategory::IncompleteConfig,
        "success=true 且 limits 为空必须是配置不完整错误，禁止显示 0%"
    );
    assert!(err.needs_user_action());
}

#[test]
fn 智谱未知unit编码解出窗口未确认且拒绝展示() {
    // TIME_LIMIT 用 unit=5，含义未确认。构造一个 TOKENS_LIMIT 版本来验证行为。
    let body = serde_json::json!({
        "code": 200, "success": true,
        "data": { "limits": [
            { "type": "TOKENS_LIMIT", "unit": 99, "number": 1, "percentage": 25 }
        ]}
    })
    .to_string();

    let snap = zhipu::Zhipu {
        site: quota_core::Site::Cn,
    }
    .parse(&RawResponse::new(200, body))
    .unwrap();

    let q = &snap.quotas[0];
    assert!(!q.window.confirmed, "未观测过的 unit 编码不得当作已知");
    assert!(
        !q.is_displayable(),
        "窗口未确认时必须拒绝展示，猜一个时长比不显示更糟"
    );
}

#[test]
fn kimi_成功响应解析出长短两个窗口() {
    let snap = kimi::KimiCode
        .parse(&res("kimi/success.json", 200))
        .unwrap();

    assert_eq!(snap.provider_id, ProviderId::KimiCode);
    assert_eq!(snap.quotas.len(), 2, "顶层 usage + limits[0]");

    let long = &snap.quotas[0];
    assert_eq!(
        long.window.duration,
        Duration::from_secs(7 * 86_400),
        "顶层 usage 是长窗口"
    );
    assert_eq!(long.used, Some(250), "实测：usage 直接提供 used");
    assert_eq!(long.limit, Some(1000));
    assert_eq!(long.derive_percent(), Some(25.0));

    let short = &snap.quotas[1];
    assert_eq!(
        short.window.duration,
        Duration::from_secs(5 * 3600),
        "300 分钟 = 5 小时"
    );
    assert_eq!(
        short.used,
        Some(250),
        "detail 只给 remaining，used = 1000 - 750"
    );
    assert!(short.reset_at.is_some());
}

#[test]
fn kimi_短窗口识别不依赖数组顺序() {
    // limits 的顺序与条目数都没有保证，把 5 小时那条放在后面也必须能认出来。
    let body = serde_json::json!({
        "limits": [
            { "window": { "duration": 7, "timeUnit": "TIME_UNIT_DAY" },
              "detail": { "limit": "100", "remaining": "50" } },
            { "window": { "duration": 300, "timeUnit": "TIME_UNIT_MINUTE" },
              "detail": { "limit": "100", "remaining": "90" } }
        ]
    })
    .to_string();

    let snap = kimi::KimiCode.parse(&RawResponse::new(200, body)).unwrap();
    assert_eq!(
        snap.quotas[0].window.duration,
        Duration::from_secs(7 * 86_400)
    );
    assert_eq!(
        snap.quotas[1].window.duration,
        Duration::from_secs(5 * 3600)
    );
}

#[test]
fn kimi_detail缺失时回退到条目本身() {
    let body = serde_json::json!({
        "limits": [
            { "window": { "duration": 300, "timeUnit": "TIME_UNIT_MINUTE" },
              "limit": "1000", "remaining": "900" }
        ]
    })
    .to_string();

    let snap = kimi::KimiCode.parse(&RawResponse::new(200, body)).unwrap();
    assert_eq!(
        snap.quotas[0].used,
        Some(100),
        "detail 缺失时字段直接挂在条目上"
    );
}

#[test]
fn kimi_重置时间四种字段名都要认() {
    for key in ["reset_at", "resetAt", "reset_time", "resetTime"] {
        let body = serde_json::json!({
            "usage": { "limit": "1000", "remaining": "750", key: "2026-01-15T08:00:00Z" }
        })
        .to_string();
        let snap = kimi::KimiCode.parse(&RawResponse::new(200, body)).unwrap();
        assert!(snap.quotas[0].reset_at.is_some(), "{key} 必须被识别");
    }
}

#[test]
fn kimi_缺字段时used解出none而非零() {
    // 现有 AIQuotaMonitor 的 ToQuotaRow() 在此处填 0，导致缺字段被渲染成 0%。
    // 这条测试就是防止 QuotaDock 重蹈覆辙——见 §4.4。
    let snap = kimi::KimiCode.parse(&res("kimi/missing-fields.json", 200));

    // usage 与 detail 都只有 limit 没有 remaining/used，无从推导，
    // 因此两条都解析不出来，整体应报结构错误而不是产生 0% 的条目。
    let err = snap.expect_err("无法推导用量时不得返回成功");
    assert!(matches!(
        err.category,
        ErrorCategory::UnexpectedResponse { .. }
    ));
}

#[test]
fn kimi_接口自报鉴权方式为api_key() {
    // 接口在成功响应里自报 authentication.method，这是凭据类型最硬的证据。
    let json: serde_json::Value = serde_json::from_str(&fixture("kimi/success.json")).unwrap();
    assert_eq!(
        json["authentication"]["method"], "METHOD_API_KEY",
        "凭据是静态 API Key，无需 OAuth 刷新流程"
    );
    assert_eq!(json["authentication"]["scope"], "FEATURE_CODING");
}

#[test]
fn 智谱authorization用裸key() {
    // 实测两种写法都可用，采用裸 key 与现有 AIQuotaMonitor 实现保持一致。
    assert_eq!(zhipu::authorization("abc.def"), "abc.def");
    assert_eq!(
        zhipu::host(quota_core::Site::Cn),
        "https://open.bigmodel.cn"
    );
    assert_eq!(zhipu::host(quota_core::Site::Global), "https://api.z.ai");
}
