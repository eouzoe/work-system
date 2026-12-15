#!/usr/bin/env python3
import argparse
import json
import os
import re
import subprocess
import sys
import tempfile

BEGIN = "<!-- BEGIN GENERATED TOOL INVENTORY -->"
END = "<!-- END GENERATED TOOL INVENTORY -->"


def server_tools(binary: str) -> list[str]:
    msgs = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "gen-inventory", "version": "0"}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
    ]
    inp = "\n".join(json.dumps(m) for m in msgs) + "\n"
    with tempfile.TemporaryDirectory(prefix="ws-inventory-") as td:
        env = dict(os.environ)
        env["WS_ENGINE_DIR"] = td
        proc = subprocess.run([binary], input=inp, capture_output=True, text=True, env=env, timeout=60)
    for line in proc.stdout.splitlines():
        try:
            obj = json.loads(line)
        except Exception:
            continue
        if obj.get("id") == 2:
            tools = obj.get("result", {}).get("tools", [])
            return sorted(t.get("name", "") for t in tools if t.get("name"))
    raise RuntimeError(f"tools/list 無回應（exit={proc.returncode}, stderr={proc.stderr[:200]!r}）")


def plugin_tools(plugin_path: str) -> list[str]:
    if not os.path.exists(plugin_path):
        return []
    text = open(plugin_path, encoding="utf-8").read()
    names = set(re.findall(r'name:\s*"([a-z0-9_]+)"', text))
    return sorted(n for n in names if n.startswith(("work_", "doctor_", "micro_", "spawn_", "collect_", "verify_", "stage_", "audit_")))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", default=os.path.expanduser("~/src/active/work-system-rust/target/debug/work-system-rust"))
    ap.add_argument("--plugin", default=os.path.expanduser("~/.config/opencode/plugins/work-system/index.ts"))
    ap.add_argument("--skill", default="skills/work-order/SKILL.md")
    ap.add_argument("--check", action="store_true")
    args = ap.parse_args()

    body_lines = ["MCP server 工具（生成時點 binary 的 tools/list）："]
    for n in server_tools(args.binary):
        body_lines.append(f"- `{n}`")
    ptools = plugin_tools(args.plugin)
    body_lines.append("plugin 工具（自 index.ts 定義掃描）：")
    for n in ptools:
        body_lines.append(f"- `{n}`")
    if not ptools:
        body_lines.append("- （本機無 plugin 檔，略）")
    body = "\n".join(body_lines)

    text = open(args.skill, encoding="utf-8").read()
    if BEGIN not in text or END not in text:
        print(f"技能檔缺生成標記: {args.skill}", file=sys.stderr)
        return 2
    pre, rest = text.split(BEGIN, 1)
    _, post = rest.split(END, 1)
    new_text = f"{pre}{BEGIN}\n{body}\n{END}{post}"
    if args.check:
        if new_text != text:
            print("技能工具清單漂移：重新生成後與版控內容不同", file=sys.stderr)
            return 1
        print("技能工具清單：無漂移")
        return 0
    open(args.skill, "w", encoding="utf-8").write(new_text)
    print(f"已生成工具清單寫入 {args.skill}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
