//! 通过子进程验证 JSON-RPC stdio 协议与独立运行产物。

use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use tempfile::tempdir;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_counterparty-existence")
}

fn run_session(requests: &[String]) -> Vec<Value> {
    let mut child = Command::new(binary())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("启动二进制失败");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        for line in requests {
            stdin.write_all(line.as_bytes()).unwrap();
            stdin.write_all(b"\n").unwrap();
        }
        stdin.flush().unwrap();
    }
    let output = child.wait_with_output().expect("等待二进制退出");
    assert!(
        output.status.success(),
        "进程退出异常：{:?} stderr={}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).expect("stdout 应为 UTF-8");
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("响应应为 JSON"))
        .collect()
}

#[test]
fn describe_selfcheck_run_and_shutdown() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("input")).unwrap();
    std::fs::create_dir_all(root.join("workpapers")).unwrap();
    std::fs::write(
        root.join("input/list.csv"),
        "序号,函证编号,单位名称,余额\n1,C1,甲公司,100\n2,C2,乙公司,200\n",
    )
    .unwrap();
    std::fs::write(
        root.join("workpapers/status.csv"),
        "函证编号,单位名称,查询状态,查询时间,来源,证据,备注\nC1,甲公司,存续,2026-11-25,公示系统,,\nC2,乙公司,注销,2026-11-25,公示系统,,\n",
    )
    .unwrap();
    let out = root.join("out");
    let job = json!({
        "job_id": "cli-job",
        "inputs": [{"kind": "confirmation_list", "path": root.join("input/list.csv").to_string_lossy()}],
        "project": {"root": root.to_string_lossy()},
        "out_dir": out.to_string_lossy(),
        "params": {"status_file": "workpapers/status.csv"}
    });
    let requests = vec![
        json!({"jsonrpc": "2.0", "id": 1, "method": "describe"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 2, "method": "selfcheck"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 3, "method": "run", "params": {"job": job}}).to_string(),
        json!({"jsonrpc": "2.0", "id": 4, "method": "shutdown"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 5, "method": "describe"}).to_string(),
    ];
    let responses = run_session(&requests);
    // shutdown 后应立即退出，不再处理后续请求。
    assert_eq!(responses.len(), 4);

    assert_eq!(responses[0]["jsonrpc"], "2.0");
    assert_eq!(responses[0]["id"], 1);
    assert_eq!(responses[0]["result"]["id"], "counterparty-existence");
    assert_eq!(
        responses[0]["result"]["params"].as_array().unwrap().len(),
        6
    );
    assert_eq!(responses[1]["id"], 2);
    assert_eq!(responses[1]["result"]["ok"], true);
    assert_eq!(responses[2]["id"], 3);
    assert_eq!(responses[2]["result"]["status"], "success");
    assert_eq!(responses[2]["result"]["mode"], "merge");
    assert_eq!(responses[2]["result"]["summary"]["正常"], 1);
    assert_eq!(responses[2]["result"]["summary"]["非正常"], 1);
    assert_eq!(responses[2]["result"]["outputs"][0]["kind"], "xlsx");
    assert_eq!(responses[2]["result"]["outputs"][0]["path"], "result.xlsx");
    assert_eq!(responses[3]["result"], json!({"ok": true}));

    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("result.json")).unwrap()).unwrap();
    assert_eq!(payload["job_id"], "cli-job");
    assert_eq!(payload["rows"].as_array().unwrap().len(), 2);
    assert_eq!(payload["rows"][0]["status"], "存续");
    assert_eq!(payload["rows"][1]["status"], "注销");
    assert!(out.join("result.xlsx").is_file());
}

#[test]
fn protocol_errors_are_reported_without_exiting() {
    let requests = vec![
        "not-json".to_string(),
        json!({"jsonrpc": "2.0", "id": 10, "method": "unknown"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 11, "method": "run", "params": {}}).to_string(),
        json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "run",
            "params": {"job": {
                "inputs": [{"kind": "confirmation_list", "path": "Z:/不存在/list.csv"}],
                "params": {}
            }}
        })
        .to_string(),
        json!({"jsonrpc": "2.0", "id": 13, "method": "shutdown"}).to_string(),
    ];
    let responses = run_session(&requests);
    assert_eq!(responses.len(), 5);
    assert_eq!(responses[0]["id"], Value::Null);
    assert_eq!(responses[0]["error"]["code"], -32700);
    assert_eq!(responses[0]["error"]["message"], "parse error");
    assert_eq!(responses[1]["id"], 10);
    assert_eq!(responses[1]["error"]["code"], -32601);
    assert_eq!(responses[1]["error"]["message"], "unknown method: unknown");
    assert_eq!(responses[2]["id"], 11);
    assert_eq!(responses[2]["error"]["code"], -32602);
    assert_eq!(responses[2]["error"]["message"], "run 需要 params.job 对象");
    assert_eq!(responses[3]["id"], 12);
    assert_eq!(responses[3]["error"]["code"], -32603);
    assert!(responses[4]["result"]["ok"].as_bool().unwrap());
    assert_eq!(responses[4]["id"], 13);
}
