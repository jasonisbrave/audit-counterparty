//! 业务核心：状态分类、清单准备、状态合并、汇总、工具描述与 selfcheck。

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::io::{self, AppError};
use crate::{TOOL_ID, TOOL_NAME, VERSION};

/// 状态选项表：(查询状态, 状态归类, 说明)。
pub const STATUS_OPTIONS: &[(&str, &str, &str)] = &[
    ("存续", "正常", "登记状态正常"),
    ("在业", "正常", "登记状态正常"),
    ("在营", "正常", "登记状态正常"),
    ("开业", "正常", "登记状态正常"),
    ("吊销", "非正常", "吊销，发函风险高"),
    ("吊销，未注销", "非正常", "吊销未注销，发函风险高"),
    ("注销", "非正常", "注销，发函风险高"),
    ("撤销", "非正常", "撤销"),
    ("清算", "非正常", "清算中"),
    ("停业", "非正常", "停业"),
    ("迁出", "非正常", "迁出"),
    ("经营异常", "风险", "经营异常名录"),
    ("严重违法", "风险", "严重违法失信名单"),
    ("查无", "未确认", "公示系统查无/名称不一致"),
    ("名称不一致", "未确认", "清单名称与登记名称不一致"),
    ("未确认", "未确认", "未查询或无法确认"),
];

const NORMAL: &[&str] = &["存续", "在业", "在营", "开业", "正常"];
const ABNORMAL: &[&str] = &["吊销", "吊销，未注销", "注销", "撤销", "清算", "停业", "迁出"];
const RISK: &[&str] = &["经营异常", "严重违法"];

/// 发函清单行。
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub seq: String,
    pub confirm_no: String,
    pub name: String,
    pub credit_code: String,
    pub account: String,
    pub balance: f64,
    pub address: String,
    pub contact: String,
    pub query_name: String,
    pub status: String,
    pub status_class: String,
    pub query_time: String,
    pub source: String,
    pub evidence: String,
    pub evidence_hash: String,
    pub note: String,
}

impl Row {
    pub fn base(
        seq: impl Into<String>,
        confirm_no: impl Into<String>,
        name: impl Into<String>,
        credit_code: impl Into<String>,
        account: impl Into<String>,
        balance: f64,
        address: impl Into<String>,
        contact: impl Into<String>,
    ) -> Self {
        Row {
            seq: seq.into(),
            confirm_no: confirm_no.into(),
            name: name.into(),
            credit_code: credit_code.into(),
            account: account.into(),
            balance,
            address: address.into(),
            contact: contact.into(),
            query_name: String::new(),
            status: String::new(),
            status_class: String::new(),
            query_time: String::new(),
            source: String::new(),
            evidence: String::new(),
            evidence_hash: String::new(),
            note: String::new(),
        }
    }

    /// 输出到 result.json 的对象，键顺序与 Python 版一致。
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("seq".to_string(), Value::String(self.seq.clone()));
        map.insert(
            "confirm_no".to_string(),
            Value::String(self.confirm_no.clone()),
        );
        map.insert("name".to_string(), Value::String(self.name.clone()));
        map.insert(
            "credit_code".to_string(),
            Value::String(self.credit_code.clone()),
        );
        map.insert("account".to_string(), Value::String(self.account.clone()));
        map.insert("balance".to_string(), json!(self.balance));
        map.insert("address".to_string(), Value::String(self.address.clone()));
        map.insert("contact".to_string(), Value::String(self.contact.clone()));
        map.insert(
            "query_name".to_string(),
            Value::String(self.query_name.clone()),
        );
        map.insert("status".to_string(), Value::String(self.status.clone()));
        map.insert(
            "status_class".to_string(),
            Value::String(self.status_class.clone()),
        );
        map.insert(
            "query_time".to_string(),
            Value::String(self.query_time.clone()),
        );
        map.insert("source".to_string(), Value::String(self.source.clone()));
        map.insert("evidence".to_string(), Value::String(self.evidence.clone()));
        map.insert(
            "evidence_hash".to_string(),
            Value::String(self.evidence_hash.clone()),
        );
        map.insert("note".to_string(), Value::String(self.note.clone()));
        Value::Object(map)
    }
}

/// 人工填写的状态行。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StatusRow {
    pub seq: String,
    pub confirm_no: String,
    pub name: String,
    pub query_name: String,
    pub status: String,
    pub query_time: String,
    pub source: String,
    pub evidence: String,
    pub note: String,
}

/// 汇总指标。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub total: usize,
    pub normal: usize,
    pub abnormal: usize,
    pub risk: usize,
    pub unknown: usize,
    pub with_evidence: usize,
    pub with_status: usize,
}

impl Summary {
    /// 与 Python 版 dict 键顺序一致的 (指标, 值) 列表。
    pub fn pairs(&self) -> Vec<(String, usize)> {
        vec![
            ("total".to_string(), self.total),
            ("正常".to_string(), self.normal),
            ("非正常".to_string(), self.abnormal),
            ("风险".to_string(), self.risk),
            ("未确认".to_string(), self.unknown),
            ("with_evidence".to_string(), self.with_evidence),
            ("with_status".to_string(), self.with_status),
        ]
    }

    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        for (key, value) in self.pairs() {
            map.insert(key, json!(value));
        }
        Value::Object(map)
    }
}

/// 将任意状态文本归类为 正常 / 非正常 / 风险 / 未确认。
pub fn classify(status: &str) -> &'static str {
    let text = status.trim();
    if NORMAL.contains(&text) {
        "正常"
    } else if ABNORMAL.contains(&text) {
        "非正常"
    } else if RISK.contains(&text) {
        "风险"
    } else {
        "未确认"
    }
}

/// 名称归一化：去空白、去常见标点、去公司后缀（仅去一次，与 Python 版一致）。
pub fn normalize_name(value: &str) -> String {
    let mut text: String = value
        .trim()
        .to_lowercase()
        .chars()
        .filter(|ch| {
            !ch.is_whitespace()
                && !matches!(
                    ch,
                    '（' | '）' | '(' | ')' | '【' | '】' | '[' | ']' | '·' | '.' | ',' | '，' | '、'
                        | ':' | '：'
                )
        })
        .collect();
    for suffix in ["股份有限公司", "有限责任公司", "有限公司", "公司", "集团"] {
        if text.ends_with(suffix) {
            let trimmed_len = text.len() - suffix.len();
            text.truncate(trimmed_len);
            return text;
        }
    }
    text
}

/// prepare 模式：生成待查询清单。
pub fn prepare(rows: &[Row]) -> Vec<Row> {
    rows.iter()
        .map(|row| {
            let mut item = row.clone();
            item.query_name = row.name.clone();
            item.status = "未查询".to_string();
            item.status_class = "未确认".to_string();
            item.query_time = String::new();
            item.source = String::new();
            item.evidence = String::new();
            item.evidence_hash = String::new();
            item.note = String::new();
            item
        })
        .collect()
}

/// merge 模式：按 序号 -> 函证编号 -> 归一化名称 匹配状态行并分类。
pub fn merge(rows: &[Row], status_rows: &[StatusRow]) -> Vec<Row> {
    let mut by_seq: HashMap<&str, &StatusRow> = HashMap::new();
    let mut by_confirm: HashMap<&str, &StatusRow> = HashMap::new();
    let mut by_name: HashMap<String, &StatusRow> = HashMap::new();
    for item in status_rows {
        if !item.seq.trim().is_empty() {
            by_seq.insert(item.seq.as_str(), item);
        }
        if !item.confirm_no.trim().is_empty() {
            by_confirm.insert(item.confirm_no.as_str(), item);
        }
        let normalized = normalize_name(&item.name);
        if !normalized.is_empty() {
            by_name.insert(normalized, item);
        }
    }

    let mut merged = Vec::with_capacity(rows.len());
    for row in rows {
        let mut match_row: Option<&StatusRow> = None;
        if !row.seq.trim().is_empty() {
            match_row = by_seq.get(row.seq.as_str()).copied();
        }
        if match_row.is_none() && !row.confirm_no.trim().is_empty() {
            match_row = by_confirm.get(row.confirm_no.as_str()).copied();
        }
        if match_row.is_none() {
            match_row = by_name.get(&normalize_name(&row.name)).copied();
        }

        match match_row {
            Some(item) => {
                let mut status = item.status.trim().to_string();
                if status.is_empty() {
                    status = "未确认".to_string();
                }
                if status == "未查询" {
                    status = "未确认".to_string();
                }
                let query_name = if item.query_name.is_empty() {
                    row.name.clone()
                } else {
                    item.query_name.clone()
                };
                let mut merged_row = row.clone();
                merged_row.query_name = query_name;
                merged_row.status_class = classify(&status).to_string();
                merged_row.status = status;
                merged_row.query_time = item.query_time.clone();
                merged_row.source = item.source.clone();
                merged_row.evidence = item.evidence.clone();
                merged_row.evidence_hash = String::new();
                merged_row.note = item.note.clone();
                merged.push(merged_row);
            }
            None => {
                let mut merged_row = row.clone();
                merged_row.query_name = row.name.clone();
                merged_row.status = "未确认".to_string();
                merged_row.status_class = "未确认".to_string();
                merged_row.query_time = String::new();
                merged_row.source = String::new();
                merged_row.evidence = String::new();
                merged_row.evidence_hash = String::new();
                merged_row.note = "未找到状态记录".to_string();
                merged.push(merged_row);
            }
        }
    }
    merged
}

/// 汇总各归类数量、有证据数量与已填状态数量。
pub fn summarize(rows: &[Row]) -> Summary {
    let mut summary = Summary {
        total: rows.len(),
        normal: 0,
        abnormal: 0,
        risk: 0,
        unknown: 0,
        with_evidence: 0,
        with_status: 0,
    };
    for row in rows {
        match row.status_class.as_str() {
            "正常" => summary.normal += 1,
            "非正常" => summary.abnormal += 1,
            "风险" => summary.risk += 1,
            "未确认" => summary.unknown += 1,
            _ => summary.unknown += 1,
        }
        if !row.evidence.is_empty() {
            summary.with_evidence += 1;
        }
        if !matches!(row.status.as_str(), "" | "未查询" | "未确认") {
            summary.with_status += 1;
        }
    }
    summary
}

/// 计算证据文件哈希；相对路径基于 project_root，文件不存在返回空串。
pub fn evidence_hash(root: &Path, value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    let path = Path::new(value);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    if path.is_file() {
        io::sha256_file(&path).unwrap_or_default()
    } else {
        String::new()
    }
}

/// Python 风格 `json.dumps(value, ensure_ascii=False)`：分隔符带空格，保留中文。
pub fn python_json_dumps(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => {
            if *flag {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Value::Number(number) => number.to_string(),
        Value::String(text) => serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string()),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(python_json_dumps).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(key, item)| {
                    format!(
                        "{}: {}",
                        serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_string()),
                        python_json_dumps(item)
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// Python `str()` 近似实现，用于将非字符串 JSON 值转换为路径/文本。
pub fn python_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(flag) => {
            if *flag {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Array(_) | Value::Object(_) => python_json_dumps(value),
    }
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().map(|v| v != 0.0).unwrap_or(true),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

fn optional_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.trim().to_string(),
        Some(Value::Null) | None => String::new(),
        Some(other) if truthy(Some(other)) => python_str(other).trim().to_string(),
        _ => String::new(),
    }
}

/// 解析 job 的 params：Python `dict(job.get("params") or {})`。
fn job_params(job: &Map<String, Value>) -> Result<Map<String, Value>, AppError> {
    match job.get("params") {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(map)) => Ok(map.clone()),
        Some(value) if !truthy(Some(value)) => Ok(Map::new()),
        Some(_) => Err(AppError::invalid("job.params 必须是对象")),
    }
}

fn job_inputs(job: &Map<String, Value>) -> Result<Vec<Value>, AppError> {
    match job.get("inputs") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => Ok(items.clone()),
        Some(value) if !truthy(Some(value)) => Ok(Vec::new()),
        Some(_) => Err(AppError::invalid("job.inputs 必须是数组")),
    }
}

fn project_root(job: &Map<String, Value>) -> PathBuf {
    let root = job
        .get("project")
        .and_then(Value::as_object)
        .and_then(|project| project.get("root"));
    if truthy(root) {
        PathBuf::from(python_str(root.unwrap_or(&Value::Null)))
    } else {
        PathBuf::from(".")
    }
}

/// 绝对化并进行词法归一化（不要求路径存在）。
fn absolute_lexical(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut result = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !result.pop() {
                    result.push("..");
                }
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}

fn canonical_or_lexical(path: &Path) -> PathBuf {
    match std::fs::canonicalize(path) {
        Ok(value) => value,
        Err(_) => absolute_lexical(path),
    }
}

/// 读取并合并项目内状态文件；校验必须位于 input/ 或 workpapers/。
/// 展示路径：去掉 Windows canonicalize 可能附带的 `\\?\` 前缀。
fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(stripped) = text.strip_prefix(r"\\?\") {
        if let Some(unc) = stripped.strip_prefix(r"UNC\") {
            return format!(r"\\{unc}");
        }
        return stripped.to_string();
    }
    text.to_string()
}

fn resolve_status_path(project_root: &Path, status_file: &str) -> Result<PathBuf, AppError> {
    let root = canonical_or_lexical(project_root);
    let raw = Path::new(status_file);
    let joined = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        root.join(raw)
    };
    let resolved = canonical_or_lexical(&joined);
    let allowed = [root.join("input"), root.join("workpapers")];
    let inside = allowed
        .iter()
        .any(|base| resolved == *base || resolved.starts_with(base));
    if !inside {
        return Err(AppError::invalid(format!(
            "状态文件必须在项目 input/ 或 workpapers/ 内：{}",
            display_path(&resolved)
        )));
    }
    if !resolved.is_file() {
        return Err(AppError::invalid(format!(
            "状态文件不存在：{}",
            display_path(&resolved)
        )));
    }
    Ok(resolved)
}

fn now_text() -> String {
    chrono::Local::now()
        .fixed_offset()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// 执行 job，写出 result.xlsx / result.json，并返回对外的运行结果 JSON。
pub fn run_job(job: &Map<String, Value>) -> Result<Value, AppError> {
    let params = job_params(job)?;
    let inputs = job_inputs(job)?;
    let list_input = inputs
        .iter()
        .find(|item| {
            item.as_object()
                .and_then(|map| map.get("kind"))
                .and_then(Value::as_str)
                == Some("confirmation_list")
        })
        .and_then(Value::as_object)
        .ok_or_else(|| AppError::invalid("job.inputs 需要 confirmation_list 输入"))?;
    let list_path_value = list_input
        .get("path")
        .ok_or_else(|| AppError::invalid("confirmation_list 输入缺少 path"))?;
    let list_path = PathBuf::from(python_str(list_path_value));

    let sheet_list = params
        .get("sheet_list")
        .filter(|value| truthy(Some(value)))
        .map(python_str);
    let columns_list = params.get("columns_list");
    let rows = io::read_list(&list_path, sheet_list.as_deref(), columns_list)?;

    let status_file = optional_text(params.get("status_file"));
    let mut mode = match params.get("mode") {
        Some(value) if truthy(Some(value)) => python_str(value).trim().to_string(),
        _ => "auto".to_string(),
    };
    if mode == "auto" {
        mode = if status_file.is_empty() {
            "prepare".to_string()
        } else {
            "merge".to_string()
        };
    }
    if mode != "prepare" && mode != "merge" {
        return Err(AppError::invalid(format!("未知 mode：{mode}")));
    }

    let root_path = project_root(job);
    let result_rows = if mode == "merge" {
        if status_file.is_empty() {
            return Err(AppError::invalid("merge 模式需要 params.status_file"));
        }
        let status_path = resolve_status_path(&root_path, &status_file)?;
        let sheet_status = params
            .get("sheet_status")
            .filter(|value| truthy(Some(value)))
            .map(python_str);
        let columns_status = params.get("columns_status");
        let status_rows =
            io::read_status(&status_path, sheet_status.as_deref(), columns_status)?;
        let mut merged = merge(&rows, &status_rows);
        for row in &mut merged {
            row.evidence_hash = evidence_hash(&root_path, &row.evidence);
        }
        merged
    } else {
        prepare(&rows)
    };
    let summary = summarize(&result_rows);

    let job_id = job
        .get("job_id")
        .cloned()
        .unwrap_or_else(|| Value::String(String::new()));
    let generated_at = now_text();
    let row_values: Vec<Value> = result_rows.iter().map(Row::to_json).collect();

    let mut payload = Map::new();
    payload.insert("job_id".to_string(), job_id);
    payload.insert("tool".to_string(), Value::String(TOOL_ID.to_string()));
    payload.insert(
        "tool_version".to_string(),
        Value::String(VERSION.to_string()),
    );
    payload.insert(
        "generated_at".to_string(),
        Value::String(generated_at.clone()),
    );
    payload.insert(
        "status".to_string(),
        Value::String("success".to_string()),
    );
    payload.insert("mode".to_string(), Value::String(mode.clone()));
    payload.insert("inputs".to_string(), Value::Array(inputs));
    payload.insert("params".to_string(), Value::Object(params));
    payload.insert("summary".to_string(), summary.to_json());
    payload.insert("rows".to_string(), Value::Array(row_values));
    payload.insert("outputs".to_string(), Value::Array(Vec::new()));
    let mut payload = Value::Object(payload);

    let out_dir = match job.get("out_dir") {
        Some(value) if truthy(Some(value)) => PathBuf::from(python_str(value)),
        _ => PathBuf::from("."),
    };
    let sheets = io::build_sheets(&payload, &mode)?;
    let result_path = io::write_result(&out_dir, &mut payload, &sheets)?;

    let outputs = payload
        .get("outputs")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let mut result = Map::new();
    result.insert("status".to_string(), Value::String("success".to_string()));
    result.insert("mode".to_string(), Value::String(mode));
    result.insert("summary".to_string(), summary.to_json());
    result.insert("result_path".to_string(), Value::String(result_path));
    result.insert("outputs".to_string(), outputs);
    Ok(Value::Object(result))
}

/// 工具描述（与 Python 版 describe() 结构一致）。
pub fn describe() -> Value {
    let mode = json!({
        "name": "mode",
        "label": "模式",
        "desc": "prepare=生成查询清单；merge=合并人工填写结果；auto=有 status_file 则 merge",
        "type": "enum",
        "options": ["auto", "prepare", "merge"],
        "required": false,
    });
    let status_file = json!({
        "name": "status_file",
        "label": "状态结果文件",
        "desc": "人工填写后的 Excel/CSV；merge 模式必需",
        "type": "string",
        "required": false,
    });
    let sheet_list = json!({
        "name": "sheet_list",
        "label": "清单工作表",
        "desc": "Excel sheet 名；缺省第一个",
        "type": "string",
        "required": false,
    });
    let sheet_status = json!({
        "name": "sheet_status",
        "label": "状态工作表",
        "desc": "Excel sheet 名；缺省第一个",
        "type": "string",
        "required": false,
    });
    let columns_list = json!({
        "name": "columns_list",
        "label": "清单列映射",
        "desc": "可选：{标准字段: 实际列名}",
        "type": "object",
        "required": false,
    });
    let columns_status = json!({
        "name": "columns_status",
        "label": "状态列映射",
        "desc": "可选：{标准字段: 实际列名}",
        "type": "object",
        "required": false,
    });
    json!({
        "id": TOOL_ID,
        "name": TOOL_NAME,
        "version": VERSION,
        "input_kinds": ["confirmation_list"],
        "params": [mode, status_file, sheet_list, sheet_status, columns_list, columns_status],
        "outputs": ["result.xlsx", "result.json"],
        "network": "none",
    })
}

/// 自检：验证 xlsx 读写闭环、合并分类样例与 prepare 样例。
pub fn selfcheck() -> Value {
    let mut checks: Vec<Value> = Vec::new();

    let roundtrip_ok = match xlsx_roundtrip() {
        Ok(()) => json!({"name": "xlsx_roundtrip", "ok": true}),
        Err(err) => json!({"name": "xlsx_roundtrip", "ok": false, "error": err}),
    };
    checks.push(roundtrip_ok);

    let rows = sample_rows();
    let status_rows = vec![
        StatusRow {
            seq: "1".to_string(),
            confirm_no: "C1".to_string(),
            name: "甲公司".to_string(),
            query_name: "甲公司".to_string(),
            status: "存续".to_string(),
            query_time: "2026-11-25".to_string(),
            source: "公示系统".to_string(),
            ..StatusRow::default()
        },
        StatusRow {
            seq: "2".to_string(),
            confirm_no: "C2".to_string(),
            name: "乙公司".to_string(),
            query_name: "乙公司".to_string(),
            status: "注销".to_string(),
            query_time: "2026-11-25".to_string(),
            source: "公示系统".to_string(),
            ..StatusRow::default()
        },
    ];
    let merged = merge(&rows, &status_rows);
    let summary = summarize(&merged);
    let ok = summary.normal == 1 && summary.abnormal == 1 && summary.unknown == 0;
    checks.push(json!({"name": "merge_sample", "ok": ok, "summary": summary.to_json()}));

    let prepared = prepare(&rows);
    let prepare_ok = !rows.is_empty() && !prepared.is_empty();
    let mut prepare_check = Map::new();
    prepare_check.insert("name".to_string(), Value::String("prepare_sample".to_string()));
    prepare_check.insert("ok".to_string(), Value::Bool(prepare_ok));
    checks.push(Value::Object(prepare_check));

    let all_ok = checks.iter().all(|item| {
        item.get("ok")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    });
    json!({"ok": all_ok, "checks": checks})
}

fn sample_rows() -> Vec<Row> {
    vec![
        Row::base("1", "C1", "甲公司", "", "1122", 100.0, "", ""),
        Row::base("2", "C2", "乙公司", "", "1122", 200.0, "", ""),
    ]
}

fn xlsx_roundtrip() -> Result<(), String> {
    use calamine::Reader as _;
    use rust_xlsxwriter::Workbook;
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "counterparty-existence-selfcheck-{}-{}-{}",
        std::process::id(),
        unique,
        nanos
    ));
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let path = dir.join("selfcheck.xlsx");
    let result = (|| -> Result<(), String> {
        let mut workbook = Workbook::new();
        let worksheet = workbook.add_worksheet();
        worksheet
            .write_string(0, 0, "单位名称")
            .map_err(|err| err.to_string())?;
        worksheet
            .write_string(1, 0, "甲公司")
            .map_err(|err| err.to_string())?;
        workbook.save(&path).map_err(|err| err.to_string())?;
        let mut opened = calamine::open_workbook_auto(&path).map_err(|err| err.to_string())?;
        let range = opened
            .worksheet_range("Sheet1")
            .map_err(|err| err.to_string())?;
        let text = range
            .get((1, 0))
            .map(io::data_to_text)
            .unwrap_or_default();
        if text != "甲公司" {
            return Err(format!("xlsx 读回内容不一致：{text}"));
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir(&dir);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row> {
        vec![
            Row::base("1", "C1", "甲公司", "", "1122", 100.0, "", ""),
            Row::base("2", "C2", "乙公司", "", "1122", 200.0, "", ""),
        ]
    }

    #[test]
    fn test_prepare_marks_unknown() {
        let prepared = prepare(&rows());
        assert_eq!(prepared.len(), 2);
        assert!(prepared.iter().all(|item| item.status == "未查询"));
        let summary = summarize(&prepared);
        assert_eq!(summary.unknown, 2);
        assert_eq!(summary.with_status, 0);
    }

    #[test]
    fn test_merge_classifies_and_matches_by_name() {
        let status_rows = vec![
            StatusRow {
                name: "甲公司".to_string(),
                query_name: "甲公司".to_string(),
                status: "存续".to_string(),
                query_time: "2026-11-25".to_string(),
                source: "公示系统".to_string(),
                ..StatusRow::default()
            },
            StatusRow {
                name: "乙公司".to_string(),
                query_name: "乙公司".to_string(),
                status: "注销".to_string(),
                query_time: "2026-11-25".to_string(),
                source: "公示系统".to_string(),
                ..StatusRow::default()
            },
        ];
        let merged = merge(&rows(), &status_rows);
        let summary = summarize(&merged);
        assert_eq!(summary.normal, 1);
        assert_eq!(summary.abnormal, 1);
        assert_eq!(summary.unknown, 0);
        assert_eq!(merged[0].query_time, "2026-11-25");
    }

    #[test]
    fn test_missing_status_is_unknown() {
        let merged = merge(&rows(), &[]);
        let summary = summarize(&merged);
        assert_eq!(summary.unknown, 2);
        assert!(merged[0].note.contains("未找到状态记录"));
    }

    #[test]
    fn test_unknown_value_is_unknown() {
        assert_eq!(classify("未知状态"), "未确认");
        assert_eq!(classify("在营"), "正常");
        assert_eq!(classify("吊销"), "非正常");
        assert_eq!(classify("经营异常"), "风险");
    }

    #[test]
    fn merge_prefers_seq_then_confirm_then_normalized_name() {
        let rows = vec![
            Row::base("1", "C1", "甲公司", "", "1122", 100.0, "", ""),
            Row::base("2", "C2", "乙公司", "", "1122", 200.0, "", ""),
            Row::base("3", "C3", "丙公司", "", "1122", 300.0, "", ""),
        ];
        let status_rows = vec![
            StatusRow {
                seq: "1".to_string(),
                name: "别的名字".to_string(),
                status: "存续".to_string(),
                ..StatusRow::default()
            },
            StatusRow {
                confirm_no: "C2".to_string(),
                name: "别的名字".to_string(),
                status: "注销".to_string(),
                ..StatusRow::default()
            },
            StatusRow {
                name: " 丙 股份有限公司 ".to_string(),
                query_name: "丙股份有限公司".to_string(),
                status: "经营异常".to_string(),
                ..StatusRow::default()
            },
        ];
        let merged = merge(&rows, &status_rows);
        assert_eq!(merged[0].status, "存续");
        assert_eq!(merged[0].status_class, "正常");
        assert_eq!(merged[0].query_name, "甲公司");
        assert_eq!(merged[1].status, "注销");
        assert_eq!(merged[1].status_class, "非正常");
        assert_eq!(merged[2].status, "经营异常");
        assert_eq!(merged[2].status_class, "风险");
        assert_eq!(merged[2].query_name, "丙股份有限公司");
        assert_eq!(merged[2].evidence_hash, "");
    }

    #[test]
    fn merge_treats_blank_or_unqueried_status_as_unknown() {
        let rows = vec![Row::base("1", "", "甲公司", "", "", 1.0, "", "")];
        let status_rows = vec![StatusRow {
            seq: "1".to_string(),
            status: "".to_string(),
            ..StatusRow::default()
        }];
        let merged = merge(&rows, &status_rows);
        assert_eq!(merged[0].status, "未确认");

        let status_rows = vec![StatusRow {
            seq: "1".to_string(),
            status: "未查询".to_string(),
            ..StatusRow::default()
        }];
        let merged = merge(&rows, &status_rows);
        assert_eq!(merged[0].status, "未确认");
        assert_eq!(merged[0].status_class, "未确认");
    }

    #[test]
    fn normalize_name_removes_spaces_punctuation_and_one_suffix() {
        assert_eq!(normalize_name(" 甲（上海）有限公司 "), "甲上海");
        assert_eq!(normalize_name("乙集团有限公司"), "乙集团");
        assert_eq!(normalize_name("丙股份有限公司"), "丙");
        assert_eq!(normalize_name("丁"), "丁");
    }

    #[test]
    fn summarize_counts_evidence_and_status() {
        let rows = vec![
            Row {
                evidence: "e.png".to_string(),
                status: "存续".to_string(),
                status_class: "正常".to_string(),
                ..Row::base("1", "", "甲公司", "", "", 1.0, "", "")
            },
            Row {
                evidence: "".to_string(),
                status: "未确认".to_string(),
                status_class: "未确认".to_string(),
                ..Row::base("2", "", "乙公司", "", "", 1.0, "", "")
            },
        ];
        let summary = summarize(&rows);
        assert_eq!(summary.total, 2);
        assert_eq!(summary.with_evidence, 1);
        assert_eq!(summary.with_status, 1);
    }

    #[test]
    fn describe_matches_contract() {
        let described = describe();
        assert_eq!(described["id"], "counterparty-existence");
        assert_eq!(described["version"], crate::VERSION);
        assert_eq!(described["network"], "none");
        assert_eq!(
            described["outputs"],
            json!(["result.xlsx", "result.json"])
        );
        assert_eq!(described["params"].as_array().unwrap().len(), 6);
        assert_eq!(described["params"][0]["options"], json!(["auto", "prepare", "merge"]));
    }

    #[test]
    fn selfcheck_passes() {
        let result = selfcheck();
        assert_eq!(result["ok"], true);
        let names: Vec<&str> = result["checks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"xlsx_roundtrip"));
        assert!(names.contains(&"merge_sample"));
        assert!(names.contains(&"prepare_sample"));
    }
}
