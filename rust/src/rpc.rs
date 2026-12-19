//! JSON-RPC stdio 协议层：describe / selfcheck / run / shutdown。

use std::io::{BufRead, Write};

use serde_json::{json, Map, Value};

use crate::core::{self, python_str};
use crate::io::AppError;

/// JSON-RPC 错误。
#[derive(Debug, Clone)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Value,
}

impl RpcError {
    fn new(code: i64, message: impl Into<String>) -> Self {
        RpcError {
            code,
            message: message.into(),
            data: Value::Null,
        }
    }
}

/// 处理单个方法调用。
pub fn handle(method: &str, params: &Map<String, Value>) -> Result<Value, RpcError> {
    match method {
        "describe" => Ok(core::describe()),
        "selfcheck" => Ok(core::selfcheck()),
        "run" => {
            let job = match params.get("job") {
                Some(Value::Object(job)) => job,
                _ => return Err(RpcError::new(-32602, "run 需要 params.job 对象")),
            };
            match core::run_job(job) {
                Ok(result) => Ok(result),
                Err(AppError::Invalid(message)) => Err(RpcError::new(2, message)),
                Err(AppError::Internal(message)) => Err(RpcError::new(-32603, message)),
            }
        }
        "shutdown" => Ok(json!({"ok": true})),
        other => Err(RpcError::new(
            -32601,
            format!("unknown method: {other}"),
        )),
    }
}

fn write_response(writer: &mut impl Write, message: &Value) -> std::io::Result<()> {
    let line = serde_json::to_string(message).unwrap_or_else(|_| "{}".to_string());
    writer.write_all(line.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

fn method_text(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => python_str(other),
    }
}

/// 逐行读取 JSON-RPC 请求并写出响应，收到 shutdown 后退出。
pub fn serve(mut reader: impl BufRead, writer: &mut impl Write) -> std::io::Result<()> {
    let mut raw = String::new();
    loop {
        raw.clear();
        let bytes = reader.read_line(&mut raw)?;
        if bytes == 0 {
            break;
        }
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let parsed: Result<Value, _> = serde_json::from_str(line);
        let request = match parsed {
            Ok(Value::Object(map)) => map,
            Ok(_) => {
                write_response(
                    writer,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": null,
                        "error": {"code": -32600, "message": "invalid request"}
                    }),
                )?;
                continue;
            }
            Err(_) => {
                write_response(
                    writer,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": null,
                        "error": {"code": -32700, "message": "parse error"}
                    }),
                )?;
                continue;
            }
        };
        let request_id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = method_text(request.get("method"));
        let params = match request.get("params") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(map)) => map.clone(),
            Some(_) => {
                write_response(
                    writer,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": request_id,
                        "error": {"code": -32602, "message": "params 必须是对象", "data": null}
                    }),
                )?;
                continue;
            }
        };
        let response = match handle(&method, &params) {
            Ok(result) => json!({"jsonrpc": "2.0", "id": request_id, "result": result}),
            Err(err) => json!({
                "jsonrpc": "2.0",
                "id": request_id,
                "error": {"code": err.code, "message": err.message, "data": err.data}
            }),
        };
        write_response(writer, &response)?;
        if method == "shutdown" {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn describe_selfcheck_shutdown_flow() {
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"describe\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"selfcheck\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"shutdown\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"describe\"}\n",
        );
        let mut output = Vec::new();
        serve(Cursor::new(input), &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0]["id"], 1);
        assert_eq!(lines[0]["result"]["id"], "counterparty-existence");
        assert_eq!(lines[1]["id"], 2);
        assert_eq!(lines[1]["result"]["ok"], true);
        assert_eq!(lines[2]["id"], 3);
        assert_eq!(lines[2]["result"], json!({"ok": true}));
    }

    #[test]
    fn parse_unknown_and_invalid_params_errors() {
        let input = concat!(
            "not json\n",
            "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"nope\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"run\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"run\",\"params\":{\"job\":[]}}\n",
            "\n",
        );
        let mut output = Vec::new();
        serve(Cursor::new(input), &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["id"], Value::Null);
        assert_eq!(lines[0]["error"]["code"], -32700);
        assert_eq!(lines[0]["error"]["message"], "parse error");
        assert_eq!(lines[1]["id"], 5);
        assert_eq!(lines[1]["error"]["code"], -32601);
        assert_eq!(lines[1]["error"]["message"], "unknown method: nope");
        assert_eq!(lines[1]["error"]["data"], Value::Null);
        assert_eq!(lines[2]["error"]["code"], -32602);
        assert_eq!(lines[2]["error"]["message"], "run 需要 params.job 对象");
        assert_eq!(lines[3]["error"]["code"], -32602);
    }
}
