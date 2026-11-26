from __future__ import annotations

import json
import re
from datetime import datetime
from pathlib import Path
from typing import Any

import pandas as pd

from . import __version__
from .io import read_list, read_status, sha256_file, write_result

TOOL_ID = "counterparty-existence"
TOOL_NAME = "外部单位存续查询（人工）"

PARAMS: list[dict[str, Any]] = [
    {"name": "mode", "label": "模式", "desc": "prepare=生成查询清单；merge=合并人工填写结果；auto=有 status_file 则 merge", "type": "enum", "options": ["auto", "prepare", "merge"], "required": False},
    {"name": "status_file", "label": "状态结果文件", "desc": "人工填写后的 Excel/CSV；merge 模式必需", "type": "string", "required": False},
    {"name": "sheet_list", "label": "清单工作表", "desc": "Excel sheet 名；缺省第一个", "type": "string", "required": False},
    {"name": "sheet_status", "label": "状态工作表", "desc": "Excel sheet 名；缺省第一个", "type": "string", "required": False},
    {"name": "columns_list", "label": "清单列映射", "desc": "可选：{标准字段: 实际列名}", "type": "object", "required": False},
    {"name": "columns_status", "label": "状态列映射", "desc": "可选：{标准字段: 实际列名}", "type": "object", "required": False},
]

STATUS_OPTIONS = [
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
]

NORMAL = {"存续", "在业", "在营", "开业", "正常"}
ABNORMAL = {"吊销", "吊销，未注销", "注销", "撤销", "清算", "停业", "迁出"}
RISK = {"经营异常", "严重违法"}


def classify(status: Any) -> str:
    text = str(status or "").strip()
    if text in NORMAL:
        return "正常"
    if text in ABNORMAL:
        return "非正常"
    if text in RISK:
        return "风险"
    return "未确认"


def _normalize_name(value: Any) -> str:
    text = str(value or "").strip().lower()
    text = re.sub(r"\s+", "", text)
    text = re.sub(r"[（）()【】\[\]·.,，、:：]", "", text)
    for suffix in ("股份有限公司", "有限责任公司", "有限公司", "公司", "集团"):
        if text.endswith(suffix):
            return text[: -len(suffix)]
    return text


def prepare(rows: list[dict[str, Any]]) -> list[dict[str, Any]]:
    prepared: list[dict[str, Any]] = []
    for row in rows:
        prepared.append(
            {
                **row,
                "query_name": row["name"],
                "status": "未查询",
                "status_class": "未确认",
                "query_time": "",
                "source": "",
                "evidence": "",
                "evidence_hash": "",
                "note": "",
            }
        )
    return prepared


def merge(rows: list[dict[str, Any]], status_rows: list[dict[str, Any]]) -> list[dict[str, Any]]:
    by_seq = {str(item.get("seq")): item for item in status_rows if str(item.get("seq") or "").strip()}
    by_confirm = {str(item.get("confirm_no")): item for item in status_rows if str(item.get("confirm_no") or "").strip()}
    by_name = {_normalize_name(item.get("name")): item for item in status_rows if _normalize_name(item.get("name"))}

    merged: list[dict[str, Any]] = []
    for row in rows:
        match = None
        if str(row.get("seq") or "").strip() and str(row["seq"]) in by_seq:
            match = by_seq[str(row["seq"])]
        elif str(row.get("confirm_no") or "").strip() and str(row["confirm_no"]) in by_confirm:
            match = by_confirm[str(row["confirm_no"])]
        else:
            match = by_name.get(_normalize_name(row.get("name")))

        if match:
            status = str(match.get("status") or "").strip() or "未确认"
            if status == "未查询":
                status = "未确认"
            merged.append(
                {
                    **row,
                    "query_name": str(match.get("query_name") or row["name"]),
                    "status": status,
                    "status_class": classify(status),
                    "query_time": str(match.get("query_time") or ""),
                    "source": str(match.get("source") or ""),
                    "evidence": str(match.get("evidence") or ""),
                    "evidence_hash": "",
                    "note": str(match.get("note") or ""),
                }
            )
        else:
            merged.append(
                {
                    **row,
                    "query_name": row["name"],
                    "status": "未确认",
                    "status_class": "未确认",
                    "query_time": "",
                    "source": "",
                    "evidence": "",
                    "evidence_hash": "",
                    "note": "未找到状态记录",
                }
            )
    return merged


def summarize(rows: list[dict[str, Any]]) -> dict[str, Any]:
    counts = {"正常": 0, "非正常": 0, "风险": 0, "未确认": 0}
    for row in rows:
        counts[row["status_class"]] = counts.get(row["status_class"], 0) + 1
    return {
        "total": len(rows),
        **counts,
        "with_evidence": sum(1 for row in rows if row.get("evidence")),
        "with_status": sum(1 for row in rows if row.get("status") not in ("", "未查询", "未确认")),
    }


def _evidence_hash(root: Path, value: str) -> str:
    if not value:
        return ""
    path = Path(value)
    if not path.is_absolute():
        path = root / path
    if path.is_file():
        return sha256_file(path)
    return ""


def _sheets(payload: dict[str, Any], mode: str) -> dict[str, pd.DataFrame]:
    meta = pd.DataFrame(
        [
            {"项目": "工具", "值": f"{TOOL_NAME} ({TOOL_ID}) v{__version__}"},
            {"项目": "生成时间", "值": payload.get("generated_at", "")},
            {"项目": "模式", "值": mode},
            {"项目": "参数", "值": json.dumps(payload.get("params") or {}, ensure_ascii=False)},
            {"项目": "源文件", "值": json.dumps(payload.get("inputs") or [], ensure_ascii=False)},
        ]
    )
    results = pd.DataFrame(payload["rows"])
    if results.empty:
        results = pd.DataFrame(columns=["seq", "confirm_no", "name", "status", "status_class"])
    summary = pd.DataFrame([{"指标": key, "值": value} for key, value in payload["summary"].items()])
    options = pd.DataFrame(
        [{"查询状态": status, "状态归类": cls, "说明": note} for status, cls, note in STATUS_OPTIONS]
    )
    return {"说明": meta, "查询结果": results, "汇总": summary, "状态选项": options}


def run(job: dict[str, Any]) -> dict[str, Any]:
    params = dict(job.get("params") or {})
    inputs = list(job.get("inputs") or [])
    list_input = next((item for item in inputs if item.get("kind") == "confirmation_list"), None)
    if not list_input:
        raise ValueError("job.inputs 需要 confirmation_list 输入")
    list_path = Path(str(list_input["path"]))
    rows = read_list(list_path, sheet=params.get("sheet_list"), columns=params.get("columns_list"))

    status_file = str(params.get("status_file") or "").strip()
    mode = str(params.get("mode") or "auto").strip()
    if mode == "auto":
        mode = "merge" if status_file else "prepare"
    if mode not in ("prepare", "merge"):
        raise ValueError(f"未知 mode：{mode}")

    project_root = Path(str((job.get("project") or {}).get("root") or "."))
    if mode == "merge":
        if not status_file:
            raise ValueError("merge 模式需要 params.status_file")
        status_path = Path(status_file)
        if not status_path.is_absolute():
            status_path = project_root / status_path
        status_path = status_path.resolve()
        root = project_root.resolve()
        allowed = [root / "input", root / "workpapers"]
        if not any(status_path == base or base in status_path.parents for base in allowed):
            raise ValueError(f"状态文件必须在项目 input/ 或 workpapers/ 内：{status_path}")
        if not status_path.is_file():
            raise ValueError(f"状态文件不存在：{status_path}")
        status_rows = read_status(status_path, sheet=params.get("sheet_status"), columns=params.get("columns_status"))
        result_rows = merge(rows, status_rows)
        for row in result_rows:
            row["evidence_hash"] = _evidence_hash(project_root, str(row.get("evidence") or ""))
    else:
        result_rows = prepare(rows)

    summary = summarize(result_rows)
    payload = {
        "job_id": job.get("job_id", ""),
        "tool": TOOL_ID,
        "tool_version": __version__,
        "generated_at": datetime.now().astimezone().isoformat(timespec="seconds"),
        "status": "success",
        "mode": mode,
        "inputs": inputs,
        "params": params,
        "summary": summary,
        "rows": result_rows,
        "outputs": [],
    }
    out_dir = Path(str(job.get("out_dir") or "."))
    write_result(out_dir, payload, _sheets(payload, mode))
    return {
        "status": payload["status"],
        "mode": mode,
        "summary": summary,
        "result_path": str(out_dir / "result.json"),
        "outputs": payload["outputs"],
    }


def selfcheck() -> dict[str, Any]:
    checks: list[dict[str, Any]] = []
    try:
        import openpyxl  # noqa: F401

        checks.append({"name": "openpyxl", "ok": True})
    except Exception as exc:  # noqa: BLE001
        checks.append({"name": "openpyxl", "ok": False, "error": str(exc)})
    rows = [
        {"seq": "1", "confirm_no": "C1", "name": "甲公司", "credit_code": "", "account": "1122", "balance": 100.0, "address": "", "contact": ""},
        {"seq": "2", "confirm_no": "C2", "name": "乙公司", "credit_code": "", "account": "1122", "balance": 200.0, "address": "", "contact": ""},
    ]
    status_rows = [
        {"seq": "1", "confirm_no": "C1", "name": "甲公司", "query_name": "甲公司", "status": "存续", "query_time": "2026-11-25", "source": "公示系统", "evidence": "", "note": ""},
        {"seq": "2", "confirm_no": "C2", "name": "乙公司", "query_name": "乙公司", "status": "注销", "query_time": "2026-11-25", "source": "公示系统", "evidence": "", "note": ""},
    ]
    merged = merge(rows, status_rows)
    summary = summarize(merged)
    ok = summary["正常"] == 1 and summary["非正常"] == 1 and summary["未确认"] == 0
    checks.append({"name": "merge_sample", "ok": ok, "summary": summary})
    if not rows or not prepare(rows):
        checks.append({"name": "prepare_sample", "ok": False})
    return {"ok": all(item["ok"] for item in checks), "checks": checks}


def describe() -> dict[str, Any]:
    return {
        "id": TOOL_ID,
        "name": TOOL_NAME,
        "version": __version__,
        "input_kinds": ["confirmation_list"],
        "params": PARAMS,
        "outputs": ["result.xlsx", "result.json"],
        "network": "none",
    }
