from __future__ import annotations

from counterparty_plugin.core import classify, merge, prepare, summarize


def rows():
    return [
        {"seq": "1", "confirm_no": "C1", "name": "甲公司", "credit_code": "", "account": "1122", "balance": 100.0, "address": "", "contact": ""},
        {"seq": "2", "confirm_no": "C2", "name": "乙公司", "credit_code": "", "account": "1122", "balance": 200.0, "address": "", "contact": ""},
    ]


def test_prepare_marks_unknown():
    prepared = prepare(rows())
    assert len(prepared) == 2
    assert all(item["status"] == "未查询" for item in prepared)
    summary = summarize(prepared)
    assert summary["未确认"] == 2
    assert summary["with_status"] == 0


def test_merge_classifies_and_matches_by_name():
    status_rows = [
        {"seq": "", "confirm_no": "", "name": "甲公司", "query_name": "甲公司", "status": "存续", "query_time": "2026-11-25", "source": "公示系统", "evidence": "", "note": ""},
        {"seq": "", "confirm_no": "", "name": "乙公司", "query_name": "乙公司", "status": "注销", "query_time": "2026-11-25", "source": "公示系统", "evidence": "", "note": ""},
    ]
    merged = merge(rows(), status_rows)
    summary = summarize(merged)
    assert summary["正常"] == 1
    assert summary["非正常"] == 1
    assert summary["未确认"] == 0
    assert merged[0]["query_time"] == "2026-11-25"


def test_missing_status_is_unknown():
    merged = merge(rows(), [])
    summary = summarize(merged)
    assert summary["未确认"] == 2
    assert "未找到状态记录" in merged[0]["note"]


def test_unknown_value_is_unknown():
    assert classify("未知状态") == "未确认"
    assert classify("在营") == "正常"
    assert classify("吊销") == "非正常"
    assert classify("经营异常") == "风险"
