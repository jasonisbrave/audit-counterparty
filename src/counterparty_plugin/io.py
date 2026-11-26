from __future__ import annotations

import hashlib
import json
from pathlib import Path
from typing import Any

import pandas as pd


LIST_ALIASES: dict[str, tuple[str, ...]] = {
    "seq": ("序号", "清单序号", "seq"),
    "confirm_no": ("函证编号", "询证函编号", "confirm_no"),
    "name": ("单位名称", "被询证单位", "客户名称", "供应商名称", "名称", "name"),
    "credit_code": ("统一社会信用代码", "信用代码", "税号", "credit_code"),
    "account": ("科目", "科目名称", "account"),
    "balance": ("余额", "期末余额", "金额", "balance"),
    "address": ("地址", "注册地址", "函证地址", "address"),
    "contact": ("联系人", "联系方式", "contact"),
}

STATUS_ALIASES: dict[str, tuple[str, ...]] = {
    "seq": ("序号", "清单序号", "seq"),
    "confirm_no": ("函证编号", "询证函编号", "confirm_no"),
    "name": ("单位名称", "被询证单位", "客户名称", "供应商名称", "名称", "name"),
    "query_name": ("查询名称", "实际查询名称", "query_name"),
    "status": ("查询状态", "登记状态", "存续状态", "状态", "status"),
    "query_time": ("查询时间", "查询日期", "query_time"),
    "source": ("数据来源", "来源", "查询来源", "source"),
    "evidence": ("证据", "证据文件", "截图", "evidence"),
    "note": ("备注", "结论", "审计说明", "note"),
}


def _pick(df: pd.DataFrame, aliases: tuple[str, ...], columns: dict[str, str] | None, key: str) -> str | None:
    if columns and columns.get(key) in df.columns:
        return str(columns[key])
    for alias in aliases:
        if alias in df.columns:
            return alias
    return None


def _text(value: Any) -> str:
    if value is None or (isinstance(value, float) and pd.isna(value)):
        return ""
    return str(value).strip()


def _number(value: Any) -> float:
    if value is None or (isinstance(value, float) and pd.isna(value)):
        return 0.0
    if isinstance(value, (int, float)):
        return float(value)
    text = str(value).strip().replace(",", "").replace("，", "").replace(" ", "")
    if not text:
        return 0.0
    try:
        return float(text)
    except ValueError:
        return 0.0


def _read(path: Path, sheet: str | None = None) -> pd.DataFrame:
    suffix = path.suffix.lower()
    if suffix == ".csv":
        return pd.read_csv(path, dtype=object, keep_default_na=False)
    if suffix in (".xlsx", ".xls"):
        return pd.read_excel(path, sheet_name=sheet or 0, dtype=object, keep_default_na=False)
    raise ValueError(f"不支持的格式：{suffix}（当前支持 .xlsx/.xls/.csv）")


def read_list(path: Path, sheet: str | None = None, columns: dict[str, str] | None = None) -> list[dict[str, Any]]:
    df = _read(path, sheet)
    if df.empty:
        return []
    seq_col = _pick(df, LIST_ALIASES["seq"], columns, "seq")
    confirm_col = _pick(df, LIST_ALIASES["confirm_no"], columns, "confirm_no")
    name_col = _pick(df, LIST_ALIASES["name"], columns, "name")
    if not name_col:
        raise ValueError("发函清单找不到单位名称列")
    credit_col = _pick(df, LIST_ALIASES["credit_code"], columns, "credit_code")
    account_col = _pick(df, LIST_ALIASES["account"], columns, "account")
    balance_col = _pick(df, LIST_ALIASES["balance"], columns, "balance")
    address_col = _pick(df, LIST_ALIASES["address"], columns, "address")
    contact_col = _pick(df, LIST_ALIASES["contact"], columns, "contact")

    rows: list[dict[str, Any]] = []
    for index, raw in df.iterrows():
        name = _text(raw.get(name_col))
        if not name:
            continue
        rows.append(
            {
                "seq": _text(raw.get(seq_col)) if seq_col else str(len(rows) + 1),
                "confirm_no": _text(raw.get(confirm_col)) if confirm_col else "",
                "name": name,
                "credit_code": _text(raw.get(credit_col)) if credit_col else "",
                "account": _text(raw.get(account_col)) if account_col else "",
                "balance": _number(raw.get(balance_col)) if balance_col else 0.0,
                "address": _text(raw.get(address_col)) if address_col else "",
                "contact": _text(raw.get(contact_col)) if contact_col else "",
            }
        )
    return rows


def read_status(path: Path, sheet: str | None = None, columns: dict[str, str] | None = None) -> list[dict[str, Any]]:
    df = _read(path, sheet)
    if df.empty:
        return []
    seq_col = _pick(df, STATUS_ALIASES["seq"], columns, "seq")
    confirm_col = _pick(df, STATUS_ALIASES["confirm_no"], columns, "confirm_no")
    name_col = _pick(df, STATUS_ALIASES["name"], columns, "name")
    query_col = _pick(df, STATUS_ALIASES["query_name"], columns, "query_name")
    status_col = _pick(df, STATUS_ALIASES["status"], columns, "status")
    time_col = _pick(df, STATUS_ALIASES["query_time"], columns, "query_time")
    source_col = _pick(df, STATUS_ALIASES["source"], columns, "source")
    evidence_col = _pick(df, STATUS_ALIASES["evidence"], columns, "evidence")
    note_col = _pick(df, STATUS_ALIASES["note"], columns, "note")

    rows: list[dict[str, Any]] = []
    for _, raw in df.iterrows():
        rows.append(
            {
                "seq": _text(raw.get(seq_col)) if seq_col else "",
                "confirm_no": _text(raw.get(confirm_col)) if confirm_col else "",
                "name": _text(raw.get(name_col)) if name_col else "",
                "query_name": _text(raw.get(query_col)) if query_col else "",
                "status": _text(raw.get(status_col)) if status_col else "",
                "query_time": _text(raw.get(time_col)) if time_col else "",
                "source": _text(raw.get(source_col)) if source_col else "",
                "evidence": _text(raw.get(evidence_col)) if evidence_col else "",
                "note": _text(raw.get(note_col)) if note_col else "",
            }
        )
    return rows


def write_result(out_dir: Path, payload: dict[str, Any], sheets: dict[str, pd.DataFrame]) -> Path:
    out_dir.mkdir(parents=True, exist_ok=True)
    xlsx_path = out_dir / "result.xlsx"
    with pd.ExcelWriter(xlsx_path, engine="openpyxl") as writer:
        for name, frame in sheets.items():
            frame.to_excel(writer, sheet_name=name[:31], index=False)
    payload.setdefault("outputs", []).append(
        {"kind": "xlsx", "path": xlsx_path.name, "sha256": sha256_file(xlsx_path)}
    )
    (out_dir / "result.json").write_text(
        json.dumps(payload, ensure_ascii=False, indent=2, default=str) + "\n",
        encoding="utf-8",
    )
    return xlsx_path


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()
