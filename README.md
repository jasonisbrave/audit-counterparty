# 外部单位存续查询（人工）

独立运行的审计辅助工具，工具 id：`counterparty-existence`。纯 Rust 实现，不依赖 Python 或其它运行时；仅做人工/半自动的清单整理与状态合并，不自动抓取公示系统。

- 工具契约：`plugin.json`（JSON-RPC stdio，`api_version=1`）
- 使用说明：`SKILL.md`
- Rust 实现：`rust/`
- 示例项目与请求：`samples/`

## 功能

- **prepare**：读取发函清单（`.xlsx`/`.xls`/`.csv`），生成待查询清单；字段缺失时按别名识别，也支持 `columns_list` 自定义列映射。
- **人工查询**：在公示系统或事务所认可渠道逐个查询后，在状态文件中填写查询状态、查询名称、查询时间、来源、证据路径、备注。状态选项见下表。
- **merge**：按 `序号` → `函证编号` → 归一化单位名称（去空白/标点/常见公司后缀）顺序匹配，分类为 `正常` / `非正常` / `风险` / `未确认`；匹配不到记录归 `未确认` 并备注“未找到状态记录”。
- **证据哈希**：对存在的证据文件计算 SHA-256，写入 `evidence_hash`。
- **结果输出**：`result.xlsx`（`说明`、`查询结果`、`汇总`、`状态选项` 四张工作表）与 `result.json`（含 `summary`、`rows`、输出文件摘要）。
- **协议**：逐行 JSON-RPC stdio，支持 `describe`、`selfcheck`、`run`、`shutdown`。
- 全程不联网；不采集法定代表人/股东个人信息。

### 状态归类

| 查询状态 | 归类 |
|---|---|
| 存续、在业、在营、开业 | 正常 |
| 吊销、吊销，未注销、注销、撤销、清算、停业、迁出 | 非正常 |
| 经营异常、严重违法 | 风险 |
| 查无、名称不一致、未确认、未查询、空值、其它未知值 | 未确认 |

## 项目结构

```
plugin.json                     JSON-RPC 工具契约（entry 指向 Rust 二进制）
SKILL.md                        业务工作流与红线
rust/Cargo.toml                 Cargo 工程
rust/src/main.rs                stdio 入口
rust/src/lib.rs                 库入口与版本常量
rust/src/core.rs                分类、合并、汇总、run/describe/selfcheck
rust/src/io.rs                  清单/状态读取、结果写出、SHA-256
rust/src/rpc.rs                 JSON-RPC 协议处理
rust/tests/cli.rs               子进程协议集成测试
rust/tests/workflow.rs          端到端工作流集成测试
samples/                        示例清单、状态文件与 JSON-RPC 请求
```

## 构建与测试

要求 Rust 工具链 1.89 或更高版本（依赖 calamine 0.40 / rust_xlsxwriter 0.106）。

```powershell
cd rust
cargo test
cargo build --release
```

构建产物：`rust\target\release\counterparty-existence.exe`，即 `plugin.json` 中 `entry` 指向的路径。

### 测试覆盖

- `rust/src/*.rs` 内单元测试：状态分类、prepare/merge/summarize、名称归一化、CSV/Excel 读取、列映射、结果写出与哈希、describe/selfcheck、协议错误。
- `rust/tests/workflow.rs`：prepare → 人工填写 → merge 全流程，Excel 状态表/自定义列/工作表，证据哈希，空清单，输入校验与状态文件路径限制。
- `rust/tests/cli.rs`：启动真实二进制，验证 describe/selfcheck/run/shutdown、错误码、shutdown 后退出、独立产出 `result.json`/`result.xlsx`。

## 独立运行

`plugin.json` 的 `entry` 指向 `rust\target\release\counterparty-existence.exe`。按宿主约定也可直接启动该进程，通过 stdin/stdout 逐行交换 JSON-RPC 消息。以下示例均在仓库根目录执行：

```powershell
# 查看工具描述
Get-Content .\samples\request_describe.jsonl -Encoding utf8 | .\rust\target\release\counterparty-existence.exe

# prepare：生成待查询清单 -> samples\out\prepare\result.xlsx / result.json
Get-Content .\samples\request_prepare.jsonl -Encoding utf8 | .\rust\target\release\counterparty-existence.exe

# merge：合并 samples\project\workpapers\查询状态.csv -> samples\out\merge\result.xlsx / result.json
Get-Content .\samples\request_merge.jsonl -Encoding utf8 | .\rust\target\release\counterparty-existence.exe
```

### run 请求格式

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "run",
  "params": {
    "job": {
      "job_id": "job-1",
      "inputs": [
        {"kind": "confirmation_list", "path": "samples/project/input/发函清单.csv"}
      ],
      "project": {"root": "samples/project"},
      "out_dir": "samples/out/merge",
      "params": {
        "mode": "merge",
        "status_file": "workpapers/查询状态.csv",
        "sheet_list": "清单工作表（可选）",
        "sheet_status": "状态工作表（可选）",
        "columns_list": {"标准字段": "实际列名"},
        "columns_status": {"标准字段": "实际列名"}
      }
    }
  }
}
```

- `params.mode`：`auto`（默认，有 `status_file` 则 merge，否则 prepare）、`prepare`、`merge`。
- `params.status_file`：相对路径基于 `project.root`；必须位于项目的 `input/` 或 `workpapers/` 目录内，否则拒绝。
- `params.columns_*` 可用标准字段：清单为 `seq`、`confirm_no`、`name`、`credit_code`、`account`、`balance`、`address`、`contact`；状态为 `seq`、`confirm_no`、`name`、`query_name`、`status`、`query_time`、`source`、`evidence`、`note`。
- 发函清单找不到单位名称列时返回业务错误，请补列或提供 `columns_list`。
- `describe` 自带的参数说明与此一致。

### 响应与错误

正常响应：

```json
{"jsonrpc":"2.0","id":1,"result":{"status":"success","mode":"merge","summary":{"total":4,"正常":1,"非正常":1,"风险":1,"未确认":1,"with_evidence":1,"with_status":3},"result_path":"samples\\out\\merge\\result.json","outputs":[{"kind":"xlsx","path":"result.xlsx","sha256":"..."}]}}
```

错误码：`-32700` 解析错误、`-32600` 非法请求、`-32601` 未知方法、`-32602` 参数错误（如缺少 `params.job` 对象）、`2` 业务校验错误、`-32603` 内部/IO 错误。`shutdown` 返回 `{"ok":true}` 后进程退出。

## 输入文件约定

- 清单/状态文件支持 `.xlsx`、`.xls`、`.csv`；CSV 使用 UTF-8（可带 BOM）。
- 表头别名见 `rust/src/io.rs` 中的 `LIST_ALIASES` / `STATUS_ALIASES`，与 `describe` 中的参数说明互补。
- 清单中单位名称为空的行会被跳过；无序号列时按有效行顺序自动补 1、2、3…，存在序号列时空值保持为空。
- 余额会去掉千分位逗号/中文逗号/空格后解析为数值，无法解析按 0 处理。
- 状态文件不存在、越出项目目录、模式非法、缺少必需参数等返回业务错误（code 2）。

## 已知限制

- 仅支持人工查询后合并，不自动抓取公示系统、不绕验证码、不使用代理池。
- 只写出 `.xlsx`；不生成 `.xls`。Excel 输出不做样式、列宽、筛选等美化。
- CSV 仅按 UTF-8 解码，不自动识别 GBK 等旧编码；`.xls` 读取能力取决于 calamine，不保证覆盖旧式扩展格式的全部细节。
- 状态值不在选项内一律归“未确认”；查无/名称不一致/多候选不自动填“存续”，存续也不等于可直接发函，结论由审计师填写。
- 证据路径需真实可追溯；`evidence_hash` 只对当前可访问的文件计算，文件缺失时为空串。
- 证据路径按 `project.root` 解析，不按状态文件所在目录解析。
