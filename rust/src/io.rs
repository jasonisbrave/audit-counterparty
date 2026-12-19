//! 发函清单 / 状态文件的表格读写与结果输出。
//!
//! 支持 `.xlsx`、`.xls`（经由 calamine）与 `.csv`（UTF-8，兼容 BOM）。

use std::fs::File;
use std::io::Read;
use std::path::Path;

use calamine::{open_workbook_auto, Data, Reader};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::core::Row;

/// 读取失败原因：业务校验错误（对应 JSON-RPC code 2）或 IO/解析错误。
#[derive(Debug, Clone)]
pub enum AppError {
    /// 用户可修正的错误（对应 Python 版 ValueError）。
    Invalid(String),
    /// 其它内部错误（对应 Python 版未捕获异常，JSON-RPC -32603）。
    Internal(String),
}

impl AppError {
    pub fn invalid(message: impl Into<String>) -> Self {
        AppError::Invalid(message.into())
    }

    pub fn internal(message: impl Into<String>) -> Self {
        AppError::Internal(message.into())
    }

    pub fn message(&self) -> &str {
        match self {
            AppError::Invalid(message) | AppError::Internal(message) => message,
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

impl std::error::Error for AppError {}

/// 发函清单字段别名（与 Python 版 LIST_ALIASES 一致）。
pub const LIST_ALIASES: &[(&str, &[&str])] = &[
    ("seq", &["序号", "清单序号", "seq"]),
    ("confirm_no", &["函证编号", "询证函编号", "confirm_no"]),
    (
        "name",
        &["单位名称", "被询证单位", "客户名称", "供应商名称", "名称", "name"],
    ),
    (
        "credit_code",
        &["统一社会信用代码", "信用代码", "税号", "credit_code"],
    ),
    ("account", &["科目", "科目名称", "account"]),
    ("balance", &["余额", "期末余额", "金额", "balance"]),
    ("address", &["地址", "注册地址", "函证地址", "address"]),
    ("contact", &["联系人", "联系方式", "contact"]),
];

/// 状态文件字段别名（与 Python 版 STATUS_ALIASES 一致）。
pub const STATUS_ALIASES: &[(&str, &[&str])] = &[
    ("seq", &["序号", "清单序号", "seq"]),
    ("confirm_no", &["函证编号", "询证函编号", "confirm_no"]),
    (
        "name",
        &["单位名称", "被询证单位", "客户名称", "供应商名称", "名称", "name"],
    ),
    ("query_name", &["查询名称", "实际查询名称", "query_name"]),
    (
        "status",
        &["查询状态", "登记状态", "存续状态", "状态", "status"],
    ),
    ("query_time", &["查询时间", "查询日期", "query_time"]),
    ("source", &["数据来源", "来源", "查询来源", "source"]),
    ("evidence", &["证据", "证据文件", "截图", "evidence"]),
    ("note", &["备注", "结论", "审计说明", "note"]),
];

/// 表格数据（首行作为表头，其余单元格已转换为文本）。
#[derive(Debug, Default, Clone)]
struct Table {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

fn column_index(
    headers: &[String],
    aliases: &[&str],
    columns: Option<&Map<String, Value>>,
    key: &str,
) -> Option<usize> {
    if let Some(columns) = columns {
        if let Some(Value::String(wanted)) = columns.get(key) {
            if let Some(index) = headers.iter().position(|header| header == wanted) {
                return Some(index);
            }
        }
    }
    for alias in aliases {
        if let Some(index) = headers.iter().position(|header| header == alias) {
            return Some(index);
        }
    }
    None
}

fn pick(
    headers: &[String],
    aliases: &[(&str, &[&str])],
    columns: Option<&Map<String, Value>>,
    key: &str,
) -> Option<usize> {
    for (name, names) in aliases {
        if *name == key {
            return column_index(headers, names, columns, key);
        }
    }
    None
}

fn cell<'a>(row: &'a [String], index: Option<usize>) -> &'a str {
    match index {
        Some(index) => row.get(index).map(String::as_str).unwrap_or(""),
        None => "",
    }
}

fn text_value(value: &str) -> String {
    value.trim().to_string()
}

fn number_value(value: &str) -> f64 {
    let cleaned: String = value
        .trim()
        .chars()
        .filter(|ch| !matches!(ch, ',' | '，' | ' '))
        .collect();
    if cleaned.is_empty() {
        return 0.0;
    }
    match cleaned.parse::<f64>() {
        Ok(number) if number.is_finite() => number,
        _ => 0.0,
    }
}

/// Excel 单元格文本化，尽量贴近 Python 版对 pandas object 值的 `str()` 结果。
pub(crate) fn data_to_text(data: &Data) -> String {
    match data {
        Data::Empty => String::new(),
        Data::String(value) => value.clone(),
        Data::Float(value) => format_number(*value),
        Data::Int(value) => value.to_string(),
        Data::Bool(value) => {
            if *value {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Data::DateTime(value) => match value.as_datetime() {
            Some(datetime) => datetime.format("%Y-%m-%d %H:%M:%S").to_string(),
            None => value.to_string(),
        },
        Data::DateTimeIso(value) => value.clone(),
        Data::DurationIso(value) => value.clone(),
        Data::Error(value) => value.to_string(),
    }
}

fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e16 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}

fn read_csv_table(path: &Path) -> Result<Table, AppError> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .from_path(path)
        .map_err(|err| AppError::internal(format!("读取 CSV 失败：{}：{err}", path.display())))?;
    let headers_record = reader
        .headers()
        .map_err(|err| AppError::internal(format!("读取 CSV 表头失败：{}：{err}", path.display())))?
        .clone();
    let mut headers: Vec<String> = headers_record.iter().map(|item| item.to_string()).collect();
    if let Some(first) = headers.first_mut() {
        *first = first.trim_start_matches('\u{feff}').to_string();
    }
    if headers.iter().all(|header| header.is_empty()) && headers.len() <= 1 {
        return Ok(Table::default());
    }
    let mut rows: Vec<Vec<String>> = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|err| {
            AppError::internal(format!("读取 CSV 记录失败：{}：{err}", path.display()))
        })?;
        let row: Vec<String> = record.iter().map(|item| item.to_string()).collect();
        if row.iter().all(|item| item.is_empty()) {
            // 与 pandas.read_csv 一致：跳过完全空行。
            continue;
        }
        rows.push(row);
    }
    trim_trailing_empty(&mut rows);
    Ok(Table { headers, rows })
}

fn trim_trailing_empty(rows: &mut Vec<Vec<String>>) {
    while let Some(last) = rows.last() {
        if last.iter().all(|item| item.trim().is_empty()) {
            rows.pop();
        } else {
            break;
        }
    }
}

fn read_excel_table(path: &Path, sheet: Option<&str>) -> Result<Table, AppError> {
    let mut workbook = open_workbook_auto(path).map_err(|err| {
        AppError::internal(format!("打开工作簿失败：{}：{err}", path.display()))
    })?;
    let sheet_names = workbook.sheet_names().to_vec();
    if sheet_names.is_empty() {
        return Ok(Table::default());
    }
    let sheet_name = match sheet {
        Some(name) => {
            if !sheet_names.iter().any(|item| item == name) {
                return Err(AppError::invalid(format!("工作表不存在：{name}")));
            }
            name.to_string()
        }
        None => sheet_names[0].clone(),
    };
    let range = workbook
        .worksheet_range(&sheet_name)
        .map_err(|err| AppError::internal(format!("读取工作表失败：{sheet_name}：{err}")))?;
    let mut raw_rows = range.rows();
    let header_row = match raw_rows.next() {
        Some(row) => row,
        None => return Ok(Table::default()),
    };
    let headers: Vec<String> = header_row
        .iter()
        .map(|item| data_to_text(item).trim().to_string())
        .collect();
    if headers.iter().all(|header| header.is_empty()) {
        return Ok(Table::default());
    }
    let mut rows: Vec<Vec<String>> = Vec::new();
    for raw in raw_rows {
        rows.push(raw.iter().map(data_to_text).collect());
    }
    trim_trailing_empty(&mut rows);
    Ok(Table { headers, rows })
}

fn read_table(path: &Path, sheet: Option<&str>) -> Result<Table, AppError> {
    let suffix = path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_default();
    if !path.is_file() {
        return Err(AppError::internal(format!(
            "FileNotFoundError: 文件不存在：{}",
            path.display()
        )));
    }
    if suffix == "csv" {
        read_csv_table(path)
    } else if suffix == "xlsx" || suffix == "xls" {
        read_excel_table(path, sheet)
    } else {
        Err(AppError::invalid(format!(
            "不支持的格式：.{suffix}（当前支持 .xlsx/.xls/.csv）"
        )))
    }
}

fn columns_map(params: Option<&Value>) -> Option<Map<String, Value>> {
    match params {
        Some(Value::Object(map)) => Some(map.clone()),
        _ => None,
    }
}

/// 读取发函清单。
pub fn read_list(
    path: &Path,
    sheet: Option<&str>,
    columns_value: Option<&Value>,
) -> Result<Vec<Row>, AppError> {
    let columns = columns_map(columns_value);
    let table = read_table(path, sheet)?;
    if table.rows.is_empty() {
        return Ok(Vec::new());
    }
    let seq_col = pick(&table.headers, LIST_ALIASES, columns.as_ref(), "seq");
    let confirm_col = pick(&table.headers, LIST_ALIASES, columns.as_ref(), "confirm_no");
    let name_col = pick(&table.headers, LIST_ALIASES, columns.as_ref(), "name");
    let name_col = match name_col {
        Some(index) => index,
        None => return Err(AppError::invalid("发函清单找不到单位名称列")),
    };
    let credit_col = pick(&table.headers, LIST_ALIASES, columns.as_ref(), "credit_code");
    let account_col = pick(&table.headers, LIST_ALIASES, columns.as_ref(), "account");
    let balance_col = pick(&table.headers, LIST_ALIASES, columns.as_ref(), "balance");
    let address_col = pick(&table.headers, LIST_ALIASES, columns.as_ref(), "address");
    let contact_col = pick(&table.headers, LIST_ALIASES, columns.as_ref(), "contact");

    let mut rows: Vec<Row> = Vec::new();
    for raw in &table.rows {
        let name = text_value(cell(raw, Some(name_col)));
        if name.is_empty() {
            continue;
        }
        let seq = if seq_col.is_some() {
            text_value(cell(raw, seq_col))
        } else {
            (rows.len() + 1).to_string()
        };
        rows.push(Row {
            seq,
            confirm_no: text_value(cell(raw, confirm_col)),
            name,
            credit_code: text_value(cell(raw, credit_col)),
            account: text_value(cell(raw, account_col)),
            balance: if balance_col.is_some() {
                number_value(cell(raw, balance_col))
            } else {
                0.0
            },
            address: text_value(cell(raw, address_col)),
            contact: text_value(cell(raw, contact_col)),
            query_name: String::new(),
            status: String::new(),
            status_class: String::new(),
            query_time: String::new(),
            source: String::new(),
            evidence: String::new(),
            evidence_hash: String::new(),
            note: String::new(),
        });
    }
    Ok(rows)
}

/// 读取人工填写后的状态文件。
pub fn read_status(
    path: &Path,
    sheet: Option<&str>,
    columns_value: Option<&Value>,
) -> Result<Vec<crate::core::StatusRow>, AppError> {
    let columns = columns_map(columns_value);
    let table = read_table(path, sheet)?;
    if table.rows.is_empty() {
        return Ok(Vec::new());
    }
    let seq_col = pick(&table.headers, STATUS_ALIASES, columns.as_ref(), "seq");
    let confirm_col = pick(
        &table.headers,
        STATUS_ALIASES,
        columns.as_ref(),
        "confirm_no",
    );
    let name_col = pick(&table.headers, STATUS_ALIASES, columns.as_ref(), "name");
    let query_col = pick(
        &table.headers,
        STATUS_ALIASES,
        columns.as_ref(),
        "query_name",
    );
    let status_col = pick(&table.headers, STATUS_ALIASES, columns.as_ref(), "status");
    let time_col = pick(
        &table.headers,
        STATUS_ALIASES,
        columns.as_ref(),
        "query_time",
    );
    let source_col = pick(&table.headers, STATUS_ALIASES, columns.as_ref(), "source");
    let evidence_col = pick(
        &table.headers,
        STATUS_ALIASES,
        columns.as_ref(),
        "evidence",
    );
    let note_col = pick(&table.headers, STATUS_ALIASES, columns.as_ref(), "note");

    let mut rows = Vec::with_capacity(table.rows.len());
    for raw in &table.rows {
        rows.push(crate::core::StatusRow {
            seq: text_value(cell(raw, seq_col)),
            confirm_no: text_value(cell(raw, confirm_col)),
            name: text_value(cell(raw, name_col)),
            query_name: text_value(cell(raw, query_col)),
            status: text_value(cell(raw, status_col)),
            query_time: text_value(cell(raw, time_col)),
            source: text_value(cell(raw, source_col)),
            evidence: text_value(cell(raw, evidence_col)),
            note: text_value(cell(raw, note_col)),
        });
    }
    Ok(rows)
}

/// 文件 SHA-256（小写十六进制）。
pub fn sha256_file(path: &Path) -> Result<String, AppError> {
    let mut file = File::open(path)
        .map_err(|err| AppError::internal(format!("打开文件失败：{}：{err}", path.display())))?;
    let mut hasher = Sha256::new();
    // 1 MiB 缓冲区放在堆上，避免 Windows 默认 1 MiB 主线程栈溢出。
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|err| AppError::internal(format!("读取文件失败：{}：{err}", path.display())))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// 工作表内容：文本或数值单元格。
#[derive(Debug, Clone, PartialEq)]
pub enum SheetCell {
    Text(String),
    Number(f64),
}

/// 一张输出工作表。
#[derive(Debug, Clone)]
pub struct Sheet {
    pub name: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<SheetCell>>,
}

fn text_cell(value: impl Into<String>) -> SheetCell {
    SheetCell::Text(value.into())
}

/// 生成结果工作簿的四张工作表：说明 / 查询结果 / 汇总 / 状态选项。
pub fn build_sheets(payload: &Value, mode: &str) -> Result<Vec<Sheet>, AppError> {
    let generated_at = payload
        .get("generated_at")
        .and_then(Value::as_str)
        .unwrap_or("");
    let params = payload.get("params").cloned().unwrap_or(Value::Null);
    let inputs = payload.get("inputs").cloned().unwrap_or(Value::Null);
    let tool_text = format!(
        "{} ({}) v{}",
        crate::TOOL_NAME,
        crate::TOOL_ID,
        crate::VERSION
    );

    let meta = Sheet {
        name: "说明".to_string(),
        headers: vec!["项目".to_string(), "值".to_string()],
        rows: vec![
            vec![text_cell("工具"), text_cell(tool_text)],
            vec![text_cell("生成时间"), text_cell(generated_at)],
            vec![text_cell("模式"), text_cell(mode)],
            vec![
                text_cell("参数"),
                text_cell(crate::core::python_json_dumps(&params)),
            ],
            vec![
                text_cell("源文件"),
                text_cell(crate::core::python_json_dumps(&inputs)),
            ],
        ],
    };

    let rows = payload
        .get("rows")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let results = if rows.is_empty() {
        Sheet {
            name: "查询结果".to_string(),
            headers: vec![
                "seq".to_string(),
                "confirm_no".to_string(),
                "name".to_string(),
                "status".to_string(),
                "status_class".to_string(),
            ],
            rows: Vec::new(),
        }
    } else {
        let headers: Vec<String> = vec![
            "seq", "confirm_no", "name", "credit_code", "account", "balance", "address",
            "contact", "query_name", "status", "status_class", "query_time", "source",
            "evidence", "evidence_hash", "note",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        let mut sheet_rows = Vec::with_capacity(rows.len());
        for row in &rows {
            let mut cells = Vec::with_capacity(headers.len());
            for header in &headers {
                let value = row.get(header);
                if header == "balance" {
                    cells.push(SheetCell::Number(
                        value.and_then(Value::as_f64).unwrap_or(0.0),
                    ));
                } else {
                    cells.push(text_cell(json_cell_text(value)));
                }
            }
            sheet_rows.push(cells);
        }
        Sheet {
            name: "查询结果".to_string(),
            headers,
            rows: sheet_rows,
        }
    };

    let summary: Vec<(String, u64)> = payload
        .get("summary")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| value.as_u64().map(|v| (key.clone(), v)))
                .collect()
        })
        .unwrap_or_default();
    let summary_sheet = Sheet {
        name: "汇总".to_string(),
        headers: vec!["指标".to_string(), "值".to_string()],
        rows: summary
            .into_iter()
            .map(|(key, value)| vec![text_cell(key), SheetCell::Number(value as f64)])
            .collect(),
    };

    let options_sheet = Sheet {
        name: "状态选项".to_string(),
        headers: vec!["查询状态".to_string(), "状态归类".to_string(), "说明".to_string()],
        rows: crate::core::STATUS_OPTIONS
            .iter()
            .map(|(status, class, note)| {
                vec![
                    text_cell(*status),
                    text_cell(*class),
                    text_cell(*note),
                ]
            })
            .collect(),
    };

    Ok(vec![meta, results, summary_sheet, options_sheet])
}

fn json_cell_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => {
            if *flag {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Some(other) => other.to_string(),
    }
}

fn write_xlsx(path: &Path, sheets: &[Sheet]) -> Result<(), AppError> {
    let mut workbook = rust_xlsxwriter::Workbook::new();
    for sheet in sheets {
        let worksheet = workbook.add_worksheet();
        let name: String = sheet.name.chars().take(31).collect();
        worksheet
            .set_name(&name)
            .map_err(|err| AppError::internal(format!("设置工作表名称失败：{name}：{err}")))?;
        for (col, header) in sheet.headers.iter().enumerate() {
            worksheet
                .write_string(0, col as u16, header)
                .map_err(|err| AppError::internal(format!("写入表头失败：{err}")))?;
        }
        for (row_index, row) in sheet.rows.iter().enumerate() {
            let excel_row = (row_index + 1) as u32;
            for (col, cell_value) in row.iter().enumerate() {
                let col = col as u16;
                match cell_value {
                    SheetCell::Text(text) => {
                        worksheet.write_string(excel_row, col, text).map_err(|err| {
                            AppError::internal(format!("写入单元格失败：{err}"))
                        })?;
                    }
                    SheetCell::Number(number) => {
                        worksheet.write_number(excel_row, col, *number).map_err(|err| {
                            AppError::internal(format!("写入单元格失败：{err}"))
                        })?;
                    }
                }
            }
        }
    }
    workbook
        .save(path)
        .map_err(|err| AppError::internal(format!("保存工作簿失败：{}：{err}", path.display())))?;
    Ok(())
}

/// 写出 result.xlsx 与 result.json，并向 payload.outputs 追加 xlsx 摘要。
///
/// 返回 `result.json` 的路径字符串（与 Python 版 `str(out_dir / "result.json")` 对齐）。
pub fn write_result(
    out_dir: &Path,
    payload: &mut Value,
    sheets: &[Sheet],
) -> Result<String, AppError> {
    std::fs::create_dir_all(out_dir)
        .map_err(|err| AppError::internal(format!("创建输出目录失败：{}：{err}", out_dir.display())))?;
    let xlsx_path = out_dir.join("result.xlsx");
    write_xlsx(&xlsx_path, sheets)?;
    let digest = sha256_file(&xlsx_path)?;
    let output_entry = serde_json::json!({
        "kind": "xlsx",
        "path": "result.xlsx",
        "sha256": digest,
    });
    if let Some(map) = payload.as_object_mut() {
        let outputs = map
            .entry("outputs".to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Value::Array(items) = outputs {
            items.push(output_entry);
        }
    }
    let json_path = out_dir.join("result.json");
    let mut text = serde_json::to_string_pretty(payload)
        .map_err(|err| AppError::internal(format!("序列化结果失败：{err}")))?;
    text.push('\n');
    std::fs::write(&json_path, text).map_err(|err| {
        AppError::internal(format!("写入 result.json 失败：{}：{err}", json_path.display()))
    })?;
    Ok(clean_join(out_dir, "result.json"))
}

/// 近似 Python `str(Path(out_dir) / "result.json")`：去掉开头的 `./` 与重复分隔符。
pub fn clean_join(base: &Path, leaf: &str) -> String {
    use std::path::Component;
    let joined = base.join(leaf);
    let mut parts: Vec<String> = Vec::new();
    let mut prefix = String::new();
    for component in joined.components() {
        match component {
            Component::Prefix(prefix_value) => {
                prefix.push_str(prefix_value.as_os_str().to_string_lossy().as_ref());
            }
            Component::RootDir => prefix.push(std::path::MAIN_SEPARATOR),
            Component::CurDir => {}
            Component::ParentDir => parts.push("..".to_string()),
            Component::Normal(value) => parts.push(value.to_string_lossy().to_string()),
        }
    }
    if prefix.is_empty() {
        parts.join(std::path::MAIN_SEPARATOR_STR)
    } else if prefix.ends_with(std::path::MAIN_SEPARATOR) {
        format!("{prefix}{}", parts.join(std::path::MAIN_SEPARATOR_STR))
    } else {
        format!("{prefix}{}{}", std::path::MAIN_SEPARATOR, parts.join(std::path::MAIN_SEPARATOR_STR))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::run_job;
    use serde_json::json;
    use tempfile::tempdir;

    fn write_csv(path: &Path, content: &str) {
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn read_list_csv_aliases_defaults_and_number() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("清单.csv");
        write_csv(
            &path,
            "单位名称,科目,期末余额,函证编号\n甲公司,1122,\"1,200.50\",C1\n,1122,10,C2\n乙公司,1122,abc,\n",
        );
        let rows = read_list(&path, None, None).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].seq, "1");
        assert_eq!(rows[0].name, "甲公司");
        assert_eq!(rows[0].account, "1122");
        assert_eq!(rows[0].balance, 1200.5);
        assert_eq!(rows[0].confirm_no, "C1");
        assert_eq!(rows[1].seq, "2");
        assert_eq!(rows[1].name, "乙公司");
        assert_eq!(rows[1].balance, 0.0);
        assert_eq!(rows[1].confirm_no, "");
    }

    #[test]
    fn read_list_xlsx_aliases_mapping_and_blank_rows() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("清单.xlsx");
        let mut workbook = rust_xlsxwriter::Workbook::new();
        let sheet = workbook.add_worksheet();
        sheet.write_string(0, 0, "编号").unwrap();
        sheet.write_string(0, 1, "客户名称").unwrap();
        sheet.write_string(0, 2, "余额").unwrap();
        sheet.write_string(0, 3, "注册地址").unwrap();
        sheet.write_string(1, 0, "7").unwrap();
        sheet.write_string(1, 1, "甲公司").unwrap();
        sheet.write_number(1, 2, 100.0).unwrap();
        sheet.write_string(1, 3, "上海").unwrap();
        sheet.write_string(2, 1, "  ").unwrap();
        sheet.write_string(3, 1, "乙公司").unwrap();
        workbook.save(&path).unwrap();

        let columns = json!({"seq": "编号"});
        let rows = read_list(&path, None, Some(&columns)).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].seq, "7");
        assert_eq!(rows[0].balance, 100.0);
        assert_eq!(rows[0].address, "上海");
        // 存在序号列时，空单元格保持为空串（不自动补号）。
        assert_eq!(rows[1].seq, "");
        assert_eq!(rows[1].name, "乙公司");
        assert_eq!(rows[1].balance, 0.0);
    }

    #[test]
    fn read_list_missing_name_column_is_invalid() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("清单.csv");
        write_csv(&path, "科目,余额\n1122,100\n");
        let err = read_list(&path, None, None).unwrap_err();
        assert!(matches!(err, AppError::Invalid(message) if message == "发函清单找不到单位名称列"));
    }

    #[test]
    fn read_list_unsupported_extension_is_invalid() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("清单.txt");
        write_csv(&path, "单位名称\n甲公司\n");
        let err = read_list(&path, None, None).unwrap_err();
        assert!(matches!(err, AppError::Invalid(message) if message.contains("不支持的格式")));
    }

    #[test]
    fn read_status_csv_and_excel_sheet_selection() {
        let dir = tempdir().unwrap();
        let csv_path = dir.path().join("状态.csv");
        write_csv(
            &csv_path,
            "序号,单位名称,登记状态,查询日期,来源,证据文件,备注\n1,甲公司,存续,2026-11-25,公示系统,evidence/a.png,正常\n",
        );
        let rows = read_status(&csv_path, None, None).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].status, "存续");
        assert_eq!(rows[0].query_time, "2026-11-25");
        assert_eq!(rows[0].evidence, "evidence/a.png");

        let xlsx_path = dir.path().join("状态.xlsx");
        let mut workbook = rust_xlsxwriter::Workbook::new();
        let first = workbook.add_worksheet();
        first.set_name("说明").unwrap();
        first.write_string(0, 0, "无关").unwrap();
        let second = workbook.add_worksheet();
        second.set_name("查询结果").unwrap();
        second.write_string(0, 0, "单位名称").unwrap();
        second.write_string(0, 1, "查询状态").unwrap();
        second.write_string(1, 0, "甲公司").unwrap();
        second.write_string(1, 1, "注销").unwrap();
        workbook.save(&xlsx_path).unwrap();

        let rows = read_status(&xlsx_path, Some("查询结果"), None).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].status, "注销");
        let err = read_status(&xlsx_path, Some("不存在"), None).unwrap_err();
        assert!(matches!(err, AppError::Invalid(message) if message.contains("工作表不存在")));
    }

    #[test]
    fn write_result_roundtrip_and_hash() {
        let dir = tempdir().unwrap();
        let out = dir.path().join("out");
        let sheet_path = dir.path().join("input.xlsx");
        let mut workbook = rust_xlsxwriter::Workbook::new();
        let sheet = workbook.add_worksheet();
        sheet.write_string(0, 0, "序号").unwrap();
        sheet.write_string(0, 1, "函证编号").unwrap();
        sheet.write_string(0, 2, "单位名称").unwrap();
        sheet.write_string(0, 3, "余额").unwrap();
        sheet.write_number(1, 0, 1.0).unwrap();
        sheet.write_string(1, 2, "甲公司").unwrap();
        sheet.write_number(1, 3, 100.0).unwrap();
        workbook.save(&sheet_path).unwrap();

        let job = json!({
            "job_id": "j1",
            "inputs": [{"kind": "confirmation_list", "path": sheet_path.to_string_lossy()}],
            "project": {"root": dir.path().to_string_lossy()},
            "out_dir": out.to_string_lossy(),
            "params": {"mode": "prepare"}
        });
        let job = job.as_object().unwrap().clone();
        let result = run_job(&job).unwrap();
        assert_eq!(result["mode"], "prepare");
        assert_eq!(result["summary"]["total"], 1);
        assert_eq!(result["summary"]["未确认"], 1);
        let result_path = out.join("result.json");
        let payload: Value =
            serde_json::from_str(&std::fs::read_to_string(&result_path).unwrap()).unwrap();
        assert_eq!(payload["tool"], "counterparty-existence");
        assert_eq!(payload["rows"][0]["seq"], "1");
        assert_eq!(payload["rows"][0]["status"], "未查询");
        let xlsx_path = out.join("result.xlsx");
        let digest = sha256_file(&xlsx_path).unwrap();
        assert_eq!(payload["outputs"][0]["sha256"], digest);
        assert!(std::fs::metadata(&xlsx_path).unwrap().len() > 0);

        let mut workbook = calamine::open_workbook_auto(&xlsx_path).unwrap();
        let names = workbook.sheet_names().to_vec();
        assert_eq!(names, vec!["说明", "查询结果", "汇总", "状态选项"]);
        let range = workbook.worksheet_range("查询结果").unwrap();
        let rows: Vec<Vec<String>> = range
            .rows()
            .map(|row| row.iter().map(data_to_text).collect())
            .collect();
        assert_eq!(rows[0][0], "seq");
        assert_eq!(rows[0][5], "balance");
        assert_eq!(rows[0].len(), 16);
        assert_eq!(rows[1][2], "甲公司");
        assert_eq!(rows[1][5], "100");
        assert_eq!(rows[1][8], "甲公司");
        assert_eq!(rows[1][9], "未查询");
    }

    #[test]
    fn sha256_known_vector() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("abc.txt");
        std::fs::write(&path, "abc").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
