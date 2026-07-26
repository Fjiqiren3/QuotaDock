# 阶段 0：接口实测指南

对应 [PROJECT_PLAN.md](../../PROJECT_PLAN.md) §13「阶段 0」。

> **阶段 0 已于 2026-07-26 完成。** 结论见 PROJECT_PLAN.md 第 7 节。
> 本文档保留为重跑指南——接口会变，fixture 会过期，需要定期重跑刷新。

阶段 0 的产出是**结论和 fixture**，不是要上线的代码。因此探测工具用 Node 写，
零依赖，不需要 Rust 工具链——技术路线尚未批准，此时不该引入产品级依赖。

## 已得到的结论

全部结论已回写 PROJECT_PLAN.md 第 7 节。要点：

- **智谱的额度端点在任何错误下都返回 HTTP 200**，真实错误码在 `body.code`。
  这条推翻了侦察阶段的记载，波及 §4.4、§9.2、§10.3、§14.1。
- **Kimi 凭据是静态 `sk-kimi-*` API Key**，接口自报
  `authentication.method == "METHOD_API_KEY"`，无需 token 刷新。
- **智谱 5 小时窗口不提供重置时间**，构成产品级约束，见 §7.4.1。
- 智谱裸 key 与 `Bearer` 两种写法都可用，返回结构一致。
- 智谱三个 limit 条目字段数各不相同（4/5/9），不得按下标或同构假设解析。

产出 11 份实测 fixture、3 份手工构造 fixture、52 项测试。

此外，**成功路径的解析逻辑已经用 fixture 预先验证过**
（`node --test tools/phase0-probe/providers.test.mjs`，17 项）。
成功路径在真实网络上从未执行过——没有凭据——所以先把分类器与窗口分析
锁在契约测试里，免得你那十分钟浪费在低级错误上。

这批测试同时是 PROJECT_PLAN.md §14.1「错误分类器测试」与「非 JSON 响应测试」
的 Node 版实现，阶段 B 的 Rust 适配器应逐条对应重写。其中一条刻意断言
「智谱的窗口区分字段仍未解出」——等实测补全 fixture 后它会失败，那正是提醒去
更新解析逻辑的信号。

## 剩余的部分：需要你的凭据

只有成功路径需要真实凭据。这一步大约十分钟。

### 1. 准备凭据

```bash
cd tools/phase0-probe
cp .env.example .env
```

编辑 `.env`，**只填你手上有的**。未配置的厂商会被跳过，跳过不算失败。

| 变量 | 来源 | 备注 |
| --- | --- | --- |
| `DEEPSEEK_API_KEY` | <https://platform.deepseek.com/> → API keys | 形如 `sk-xxxx` |
| `ZHIPU_API_KEY` | <https://bigmodel.cn/> → API Keys | 国内站 |
| `ZAI_API_KEY` | <https://z.ai/> | 国际站，与国内站不通用 |
| `KIMI_CODE_API_KEY` | Kimi Code 控制台 | 形如 `sk-kimi-xxxx`，**不是**开放平台的 `sk-xxxx` |
| `BIGMODEL_ORGANIZATION` / `BIGMODEL_PROJECT` | 智谱团队版 | 个人版留空 |
| `MOONSHOT_API_KEY` | Moonshot 开放平台 | 可选，仅用于确认 API 余额与套餐额度确实独立 |

`.env` 已被 `.gitignore` 排除，不会进入版本库。

Kimi 若没有 `sk-kimi-*` 形式的 key，可以先执行 `kimi login`，探测器会自动尝试读取
本机 `~/.kimi/credentials/kimi-code.json` 中的 OAuth token。两条路径正是阶段 0
要分辨的那个问题。

### 2. 运行

```bash
node probe.mjs
```

可选参数：

- `--no-write`：只探测与报告，不写 fixture
- `--keep-usage`：fixture 中保留真实用量数值（默认替换为规范值）

需要代理时，探测器通过 curl 发请求，会自动使用 `HTTPS_PROXY` / `ALL_PROXY`
环境变量。报告里只显示这些变量是否设置，不显示其值。

### 3. 读报告

输出分三段：

**「阶段 0 退出标准对照」和「接口结构描述」是可以直接分享的**——只含字段名、
类型和枚举值，不含账号数据。把这两段贴回对话即可用于回写计划。

**「实际数值」段落含你的真实额度与余额，请勿分享。** 它只用于和厂商控制台比对，
确认解析结果正确。

### 4. 产物

| 路径 | 内容 | 是否提交 |
| --- | --- | --- |
| `fixtures/` | 脱敏后的响应样本 | ✅ 提交 |
| `fixtures/MANIFEST.json` | 每份 fixture 的 provenance 与置信度 | ✅ 提交 |
| `tools/phase0-probe/raw/` | 原始响应 | ❌ 已 gitignore |
| `tools/phase0-probe/out/report.json` | 完整报告（含实际数值） | ❌ 已 gitignore |

## 凭据安全

探测器的凭据防泄漏措施，以及为什么可以信任它：

1. **凭据不进程序参数。** 请求经 curl 的 `-K -` 从 stdin 读配置，
   `ps` 看不到 Authorization 头。
2. **凭据不进 fixture。** 脱敏器先按键名与值形态替换，再对序列化文本做字面量清除
   （含 URL 编码形式、去掉 `sk-` 前缀的主体、末尾片段）。
3. **凭据不进日志。** 报告只显示指纹：可见前缀 + 长度 + sha256 前 8 位。
   刻意不显示 key 的尾部字符——尾部是常见的掩码展示位，仍属可关联信息。
4. **掩码回显也被清除。** 实测发现 DeepSeek 的 401 响应体会回显凭据末尾字符
   （`Your api key: ****xxxx is invalid`），脱敏器会把掩码后的片段归一化掉。
5. **以上都有测试。** `node --test tools/phase0-probe/sanitize.test.mjs`

提交前跑一次秘密扫描：

```bash
gitleaks detect --config .gitleaks.toml --redact
```

配置里只有一条白名单——脱敏器的测试文件。那些假凭据必须匹配凭据形态正则，
否则就测不到检测规则本身。白名单的理由写在 `.gitleaks.toml` 里，新增豁免需要评审。

## 结论记录模板

跑完后把下面这段填好，据此更新 PROJECT_PLAN.md §7.2 中标注「待实测」的条目。

```markdown
## 阶段 0 实测结论

日期：
探测器版本（git commit）：

### Kimi Code 凭据类型 ⬅ 阻塞项
- [ ] 说法 B 成立：sk-kimi-* API Key 直接可用 → quota-secrets 用静态 Key 模型
- [ ] 说法 A 成立：必须用 OAuth access token → quota-secrets 需支持过期与刷新
- [ ] 两者皆不成立 → 需重新评估 Kimi 是否进入 1.0
实际结果：

### 智谱 Authorization 头格式
- [ ] 仅 `Bearer <key>`
- [ ] 仅裸 key
- [ ] 两者皆可
国内站：            国际站：

### 窗口语义
Kimi 顶层 usage 对应：            （与控制台比对结果）
Kimi limits[0] 对应：             （探测器报告的声明时长）
智谱 5 小时窗口的区分字段位置：
智谱 周窗口是否对齐自然周：

### DeepSeek
金额是否为字符串：
返回的币种：

### 范围影响
- [ ] 6.1 的三项「必须实现」全部有可验证数据来源，范围不变
- [ ] 需要降级：（写明哪一项，降级为什么）

### 待办
- [ ] fixtures/MANIFEST.json 中 mustReplaceWithProbed 的条目已全部替换
- [ ] PROJECT_PLAN.md §7.2 的「待实测」标记已全部消除
- [ ] 进入阶段 A
```

## 重跑与维护

fixture 会随时间与现实脱节，对未公开接口尤其如此。重跑探测器即可刷新：
实测条目会被覆盖，手工构造条目会保留（`mergeManifest` 按 `provider/case` 合并）。

## 金丝雀：日常维护接口

阶段 0 之后，日常关心的问题从「接口长什么样」变成「接口变了没有」。
后者由金丝雀测试回答（§14.2）：

```bash
node tools/phase0-probe/canary.mjs            # 比对，有漂移则退出码 1
node tools/phase0-probe/canary.mjs --update   # 确认变更后刷新 fixture
```

它只比对**结构**不比对值，输出的字段路径不含账号数据，可以直接贴出来。
CI 中每日定时运行；无凭据时跳过而非失败。

发现漂移时的处理顺序：

1. 先排除网络、限流、凭据过期——请求失败不等于接口变更，工具会分别提示。
2. 确认是厂商接口变更后，先更新适配器与契约测试，**再**运行 `--update`
   刷新 fixture。顺序反了就失去了回归保护。
3. 「字段消失」优先于「新增字段」处理：前者会让解析失败，
   后者按 §12 的规则原样保留即可。
