//! 端到端工作流测试：prepare -> 人工填写状态 -> merge，以及输入校验。

use std::path::Path;

use calamine::{open_workbook_auto, Reader};
use counterparty_existence::core::run_job;
use counterparty_existence::io::{sha256_file, AppError};
use serde_json::{json, Value};
use tempfile::tempdir;

const LIST_CSV: &str = "序号,函证编号,单位名称,统一社会信用代码,科目,余额,地址,联系人\n\
1,C1,甲公司,91310000,1122,100.5,上海,\n\
2,C2,乙公司,91310001,1122,\"1,200\",北京,\n\
3,C3,丙公司,91310002,1122,300,,\n";

const STATUS_CSV: &str = "序号,单位名称,查询状态,查询名称,查询时间,数据来源,证据,备注\n\
1,甲公司,存续,甲公司,2026-11-25,公示系统,input/evidence/甲.png,\n\
2,乙公司,注销,乙公司,2026-11-25,公示系统,,\n\
,丙公司,查无,丙公司,2026-11-25,公示系统,,\n";

fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

fn setup_project() -> tempfile::TempDir {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(&root.join("input/发函清单.csv"), LIST_CSV);
    write(&root.join("workpapers/状态.csv"), STATUS_CSV);
    write(&root.join("input/evidence/甲.png"), "abc");
    dir
}

fn job_object(value: Value) -> serde_json::Map<String, Value> {
    value.as_object().unwrap().clone()
}

#[test]
fn prepare_then_merge_end_to_end() {
    let dir = setup_project();
    let root = dir.path();
    let out_prepare = root.join("out_prepare");

    let prepare_job = job_object(json!({
        "job_id": "job-prepare",
        "inputs": [{"kind": "confirmation_list", "path": root.join("input/发函清单.csv").to_string_lossy()}],
        "project": {"root": root.to_string_lossy()},
        "out_dir": out_prepare.to_string_lossy(),
        "params": {}
    }));
    let result = run_job(&prepare_job).unwrap();
    assert_eq!(result["status"], "success");
    assert_eq!(result["mode"], "prepare");
    assert_eq!(result["summary"]["total"], 3);
    assert_eq!(result["summary"]["未确认"], 3);
    assert_eq!(result["summary"]["with_status"], 0);
    assert_eq!(result["summary"]["with_evidence"], 0);
    let outputs = result["outputs"].as_array().unwrap();
    assert_eq!(outputs.len(), 1);
    assert_eq!(outputs[0]["kind"], "xlsx");
    assert_eq!(outputs[0]["path"], "result.xlsx");
    let result_path = out_prepare.join("result.json");
    assert!(result_path.is_file());
    assert!(out_prepare.join("result.xlsx").is_file());
    assert_eq!(
        result["result_path"],
        Value::String(result_path.to_string_lossy().to_string())
    );
    let payload: Value = serde_json::from_str(&std::fs::read_to_string(&result_path).unwrap()).unwrap();
    assert_eq!(payload["job_id"], "job-prepare");
    assert_eq!(payload["tool"], "counterparty-existence");
    assert_eq!(payload["tool_version"], counterparty_existence::VERSION);
    assert_eq!(payload["status"], "success");
    assert_eq!(payload["mode"], "prepare");
    assert_eq!(payload["params"], json!({}));
    assert_eq!(payload["summary"]["total"], 3);
    assert_eq!(payload["rows"].as_array().unwrap().len(), 3);
    assert_eq!(payload["rows"][0]["seq"], "1");
    assert_eq!(payload["rows"][0]["name"], "甲公司");
    assert_eq!(payload["rows"][0]["credit_code"], "91310000");
    assert_eq!(payload["rows"][0]["balance"], 100.5);
    assert_eq!(payload["rows"][0]["query_name"], "甲公司");
    assert_eq!(payload["rows"][0]["status"], "未查询");
    assert_eq!(payload["rows"][0]["status_class"], "未确认");
    assert_eq!(payload["rows"][0]["evidence_hash"], "");
    assert_eq!(payload["rows"][1]["balance"], 1200.0);
    let xlsx_path = out_prepare.join("result.xlsx");
    assert_eq!(
        payload["outputs"][0]["sha256"],
        sha256_file(&xlsx_path).unwrap()
    );
    let workbook = open_workbook_auto(&xlsx_path).unwrap();
    assert_eq!(
        workbook.sheet_names(),
        vec!["说明", "查询结果", "汇总", "状态选项"]
    );
    drop(workbook);
    let mut workbook = open_workbook_auto(&xlsx_path).unwrap();
    let results = workbook.worksheet_range("查询结果").unwrap();
    let header: Vec<String> = results
        .rows()
        .next()
        .unwrap()
        .iter()
        .map(|cell| format!("{cell:?}"))
        .collect();
    assert!(header[0].contains("seq"));
    let options = workbook.worksheet_range("状态选项").unwrap();
    assert_eq!(options.rows().count(), 17);

    // 人工填写后的状态文件放在 workpapers/，auto 模式自动进入 merge。
    let out_merge = root.join("out_merge");
    let merge_job = job_object(json!({
        "job_id": "job-merge",
        "inputs": [{"kind": "confirmation_list", "path": root.join("input/发函清单.csv").to_string_lossy()},
                   {"kind": "other", "path": "ignored"}],
        "project": {"root": root.to_string_lossy()},
        "out_dir": out_merge.to_string_lossy(),
        "params": {"status_file": "workpapers/状态.csv"}
    }));
    let result = run_job(&merge_job).unwrap();
    assert_eq!(result["mode"], "merge");
    assert_eq!(result["summary"]["total"], 3);
    assert_eq!(result["summary"]["正常"], 1);
    assert_eq!(result["summary"]["非正常"], 1);
    assert_eq!(result["summary"]["未确认"], 1);
    assert_eq!(result["summary"]["with_evidence"], 1);
    assert_eq!(result["summary"]["with_status"], 3);
    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(out_merge.join("result.json")).unwrap())
            .unwrap();
    assert_eq!(payload["params"]["status_file"], "workpapers/状态.csv");
    assert_eq!(payload["rows"][0]["status"], "存续");
    assert_eq!(payload["rows"][0]["status_class"], "正常");
    assert_eq!(payload["rows"][0]["query_time"], "2026-11-25");
    assert_eq!(payload["rows"][0]["source"], "公示系统");
    assert_eq!(payload["rows"][0]["evidence"], "input/evidence/甲.png");
    assert_eq!(
        payload["rows"][0]["evidence_hash"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(payload["rows"][1]["status"], "注销");
    assert_eq!(payload["rows"][1]["status_class"], "非正常");
    assert_eq!(payload["rows"][1]["evidence_hash"], "");
    assert_eq!(payload["rows"][2]["status"], "查无");
    assert_eq!(payload["rows"][2]["status_class"], "未确认");
    assert_eq!(payload["inputs"].as_array().unwrap().len(), 2);
    let mut workbook = open_workbook_auto(&out_merge.join("result.xlsx")).unwrap();
    let results = workbook.worksheet_range("查询结果").unwrap();
    let rows: Vec<Vec<Value>> = results
        .rows()
        .map(|row| {
            row.iter()
                .map(|cell| serde_json::to_value(format!("{cell:?}")).unwrap())
                .collect()
        })
        .collect();
    assert_eq!(rows.len(), 4);
    assert!(rows[1][9].as_str().unwrap().contains("存续"));
    assert!(rows[1][10].as_str().unwrap().contains("正常"));
}

#[test]
fn merge_with_excel_status_sheet_and_column_mapping() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(
        &root.join("input/list.csv"),
        "单位名称,函证编号\n甲股份有限公司,C1\n乙公司,C2\n",
    );
    let status_path = root.join("workpapers/status.xlsx");
    std::fs::create_dir_all(root.join("workpapers")).unwrap();
    let mut workbook = rust_xlsxwriter::Workbook::new();
    let sheet = workbook.add_worksheet();
    sheet.set_name("人工结果").unwrap();
    sheet.write_string(0, 0, "编号").unwrap();
    sheet.write_string(0, 1, "公司").unwrap();
    sheet.write_string(0, 2, "登记状态").unwrap();
    sheet.write_string(0, 3, "截图").unwrap();
    sheet.write_string(1, 0, "C1").unwrap();
    sheet.write_string(1, 1, "甲股份有限公司").unwrap();
    sheet.write_string(1, 2, "在业").unwrap();
    sheet.write_string(1, 3, "input/evidence/甲.png").unwrap();
    sheet.write_string(2, 0, "C2").unwrap();
    sheet.write_string(2, 1, "乙公司").unwrap();
    sheet.write_string(2, 2, "严重违法").unwrap();
    workbook.save(&status_path).unwrap();
    write(&root.join("input/evidence/甲.png"), "abc");

    let job = job_object(json!({
        "inputs": [{"kind": "confirmation_list", "path": root.join("input/list.csv").to_string_lossy()}],
        "project": {"root": root.to_string_lossy()},
        "out_dir": root.join("out").to_string_lossy(),
        "params": {
            "mode": "merge",
            "status_file": "workpapers/status.xlsx",
            "sheet_status": "人工结果",
            "columns_status": {"confirm_no": "编号", "name": "公司"},
            "columns_list": {"confirm_no": "函证编号"}
        }
    }));
    let result = run_job(&job).unwrap();
    assert_eq!(result["summary"]["正常"], 1);
    assert_eq!(result["summary"]["风险"], 1);
    assert_eq!(result["summary"]["未确认"], 0);
    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("out/result.json")).unwrap()).unwrap();
    assert_eq!(payload["rows"][0]["status"], "在业");
    assert_eq!(
        payload["rows"][0]["evidence_hash"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(payload["rows"][1]["status"], "严重违法");
    assert_eq!(payload["rows"][1]["status_class"], "风险");
    assert_eq!(payload["rows"][0]["note"], "");
}

#[test]
fn merge_by_normalized_name_when_no_ids() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(
        &root.join("input/list.csv"),
        "单位名称\n甲股份有限公司\n乙公司\n",
    );
    write(
        &root.join("workpapers/status.csv"),
        "单位名称,查询状态\n 甲（股份有限公司） ,存续\n 乙 公司 ,吊销，未注销\n",
    );
    let job = job_object(json!({
        "inputs": [{"kind": "confirmation_list", "path": root.join("input/list.csv").to_string_lossy()}],
        "project": {"root": root.to_string_lossy()},
        "out_dir": root.join("out").to_string_lossy(),
        "params": {"mode": "merge", "status_file": "workpapers/status.csv"}
    }));
    let result = run_job(&job).unwrap();
    assert_eq!(result["summary"]["正常"], 1);
    assert_eq!(result["summary"]["非正常"], 1);
    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("out/result.json")).unwrap()).unwrap();
    assert_eq!(payload["rows"][0]["status"], "存续");
    assert_eq!(payload["rows"][1]["status"], "吊销，未注销");
    assert_eq!(payload["rows"][1]["status_class"], "非正常");
}

#[test]
fn empty_list_produces_header_only_result() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(&root.join("input/list.csv"), "单位名称\n\n");
    let job = job_object(json!({
        "inputs": [{"kind": "confirmation_list", "path": root.join("input/list.csv").to_string_lossy()}],
        "project": {"root": root.to_string_lossy()},
        "out_dir": root.join("out").to_string_lossy(),
        "params": {}
    }));
    let result = run_job(&job).unwrap();
    assert_eq!(result["summary"]["total"], 0);
    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("out/result.json")).unwrap()).unwrap();
    assert_eq!(payload["rows"], json!([]));
    let mut workbook = open_workbook_auto(&root.join("out/result.xlsx")).unwrap();
    let range = workbook.worksheet_range("查询结果").unwrap();
    assert_eq!(range.rows().count(), 1);
    let header: Vec<String> = range
        .rows()
        .next()
        .unwrap()
        .iter()
        .map(|cell| format!("{cell:?}"))
        .collect();
    assert!(header[0].contains("seq"));
    assert!(header[4].contains("status_class"));
    assert_eq!(header.len(), 5);
    let summary = workbook.worksheet_range("汇总").unwrap();
    assert_eq!(summary.rows().count(), 8);
}

fn error_message(job: Value) -> String {
    match run_job(&job_object(job)) {
        Err(AppError::Invalid(message)) => message,
        other => panic!("期望 Invalid 错误，实际：{other:?}"),
    }
}

#[test]
fn validation_errors_match_contract() {
    let dir = setup_project();
    let root = dir.path();
    let list = root.join("input/发函清单.csv").to_string_lossy().to_string();
    let root_text = root.to_string_lossy().to_string();

    let message = error_message(json!({
        "inputs": [],
        "out_dir": root.join("out").to_string_lossy()
    }));
    assert_eq!(message, "job.inputs 需要 confirmation_list 输入");

    let message = error_message(json!({
        "inputs": [{"kind": "confirmation_list", "path": list}],
        "project": {"root": root_text},
        "out_dir": root.join("out").to_string_lossy(),
        "params": {"mode": "bad"}
    }));
    assert_eq!(message, "未知 mode：bad");

    let message = error_message(json!({
        "inputs": [{"kind": "confirmation_list", "path": list}],
        "project": {"root": root_text},
        "out_dir": root.join("out").to_string_lossy(),
        "params": {"mode": "merge"}
    }));
    assert_eq!(message, "merge 模式需要 params.status_file");

    // 状态文件在项目 input/ 与 workpapers/ 之外：拒绝。
    write(&root.join("outside.csv"), "单位名称,查询状态\n甲公司,存续\n");
    let message = error_message(json!({
        "inputs": [{"kind": "confirmation_list", "path": list}],
        "project": {"root": root_text},
        "out_dir": root.join("out").to_string_lossy(),
        "params": {"mode": "merge", "status_file": "outside.csv"}
    }));
    assert!(message.contains("状态文件必须在项目 input/ 或 workpapers/ 内"), "{message}");

    // 路径穿越同样被拒绝。
    let message = error_message(json!({
        "inputs": [{"kind": "confirmation_list", "path": list}],
        "project": {"root": root_text},
        "out_dir": root.join("out").to_string_lossy(),
        "params": {"mode": "merge", "status_file": "workpapers/../outside.csv"}
    }));
    assert!(message.contains("状态文件必须在项目 input/ 或 workpapers/ 内"), "{message}");

    let message = error_message(json!({
        "inputs": [{"kind": "confirmation_list", "path": list}],
        "project": {"root": root_text},
        "out_dir": root.join("out").to_string_lossy(),
        "params": {"mode": "merge", "status_file": "workpapers/不存在.csv"}
    }));
    assert!(message.contains("状态文件不存在"), "{message}");

    // 清单缺少单位名称列。
    write(&root.join("input/no_name.csv"), "科目,余额\n1122,1\n");
    let message = error_message(json!({
        "inputs": [{"kind": "confirmation_list", "path": root.join("input/no_name.csv").to_string_lossy()}],
        "project": {"root": root_text},
        "out_dir": root.join("out").to_string_lossy()
    }));
    assert_eq!(message, "发函清单找不到单位名称列");

    // 状态文件缺少名称/序号列时按未匹配处理，不报错。
    write(&root.join("workpapers/empty_status.csv"), "查询状态\n存续\n");
    let job = job_object(json!({
        "inputs": [{"kind": "confirmation_list", "path": list}],
        "project": {"root": root_text},
        "out_dir": root.join("out").to_string_lossy(),
        "params": {"mode": "merge", "status_file": "workpapers/empty_status.csv"}
    }));
    let result = run_job(&job).unwrap();
    assert_eq!(result["summary"]["未确认"], 3);
    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("out/result.json")).unwrap()).unwrap();
    assert_eq!(payload["rows"][0]["note"], "未找到状态记录");
}

#[test]
fn missing_input_file_is_internal_error() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let job = job_object(json!({
        "inputs": [{"kind": "confirmation_list", "path": root.join("input/none.csv").to_string_lossy()}],
        "project": {"root": root.to_string_lossy()},
        "out_dir": root.join("out").to_string_lossy()
    }));
    match run_job(&job) {
        Err(AppError::Internal(message)) => assert!(message.contains("文件不存在"), "{message}"),
        other => panic!("期望 Internal 错误，实际：{other:?}"),
    }
}
