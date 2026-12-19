//! 外部单位存续查询（人工）Rust 实现。
//!
//! 对外提供 JSON-RPC stdio 协议（describe / selfcheck / run / shutdown），
//! 业务逻辑分为核心分类合并（[`core`]）、表格读写（[`io`]）与协议层（[`rpc`]）。

pub mod core;
pub mod io;
pub mod rpc;

/// 工具标识与名称，与 plugin.json / describe 契约保持一致。
pub const TOOL_ID: &str = "counterparty-existence";
pub const TOOL_NAME: &str = "外部单位存续查询（人工）";

/// 工具版本号，与 plugin.json / Cargo.toml 保持一致。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
