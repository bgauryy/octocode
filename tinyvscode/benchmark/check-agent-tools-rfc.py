#!/usr/bin/env python3
"""Verify public tool receipts: python3 check-agent-tools-rfc.py public-chat.json.

Input contains user/assistant/exchange rows, never private thinking blocks.
This checks the recorded scenario, not unrun platform or release gates.
"""
import json
import sys
from pathlib import Path


def expanded(value):
    if isinstance(value, str):
        try:
            yield from expanded(json.loads(value))
        except (ValueError, RecursionError):
            return
    elif isinstance(value, dict):
        yield value
        for child in value.values():
            yield from expanded(child)
    elif isinstance(value, list):
        for child in value:
            yield from expanded(child)


def check(rows):
    calls, receipts, plans, worker_rows = {}, {}, [], []
    for row in rows:
        if not isinstance(row, list) or row[0] != "exchange":
            continue
        if len(row) > 2:
            plans.extend(d for d in expanded(row[2]) if d.get("sessionUpdate") == "plan")
            for event in row[2]:
                worker_rows.extend(event.get("_meta", {}).get("tinyeditor/swarm", {}).get("workers", []))
        for wire in row[1]:
            parts = wire.get("content", [])
            for part in parts if isinstance(parts, list) else []:
                if part.get("type") == "tool_use":
                    calls[part["id"]] = part
                elif part.get("type") == "tool_result":
                    receipts[part["tool_use_id"]] = list(expanded(part.get("content")))
    pairs = [(call, receipts.get(key, [])) for key, call in calls.items()]

    def matches(name, action=None):
        return [(c, r) for c, r in pairs if c["name"] == name and (action is None or c["input"].get("action") == action)]

    def success(receipt):
        return bool(receipt) and not any(d.get("isError") is True for d in receipt)

    ocr = [(c, r) for c, r in matches("search", "ocr") if success(r)]
    snapshots = {d["snapshot"] for _, r in ocr for d in r if isinstance(d.get("snapshot"), str)}
    final_plan = plans[-1] if plans else {}
    pending = any(e.get("status") == "pending" for e in final_plan.get("entries", []))
    checks = {
        "ocr_snapshot_pages": len(ocr) >= 2 and len(snapshots) == 1 and any(c["input"].get("offset", 0) > 0 for c, _ in ocr),
        "search_files_and_counts": all(any(c["input"].get("resultMode") == mode and success(r) for c, r in matches("search", "search")) for mode in ["files", "count"]),
        "codemod_fixture_saved": any(d.get("fixturesPassed", 0) >= 1 for _, r in matches("codemod", "save") for d in r),
        "codemod_pinned_run": any(c["input"].get("digest") and success(r) and any(d.get("output") == "TINY" for d in r) for c, r in matches("codemod", "run")),
        "worker_completed_both_markers": any(success(r) and any(d.get("status") == "completed" and d.get("toolErrors") == 0 and all(marker in str(d.get("result", "")) for marker in ["TINY_RFC_MCP_OK", "TINY_RFC_SKILL_OK"]) for d in r) for _, r in matches("swarm")),
        "worker_tools_executed": any(all(any(step.get("tool") == tool and step.get("status") == "completed" for step in worker.get("trail", [])) for tool in ["mcp", "skill"]) for worker in worker_rows),
        "plan_read_without_clearing": pending and any(success(r) for _, r in matches("plan", "get")),
        "compaction_executed": any(success(r) for _, r in matches("compact")),
    }
    return {"ok": all(checks.values()), "checks": checks, "toolCalls": len(calls), "errorReceipts": sum(not success(r) for _, r in pairs)}


if __name__ == "__main__":
    result = check(json.loads(Path(sys.argv[1]).read_text()))
    print(json.dumps(result, indent=2))
    raise SystemExit(0 if result["ok"] else 1)
