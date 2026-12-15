#!/usr/bin/env python3
import argparse
import json
import subprocess
import sys

REPO = "eouzoe/work-system-ts"


def gh_json(args: list[str]):
    out = subprocess.run(["gh", "api", *args], capture_output=True, text=True, check=True)
    return json.loads(out.stdout)


def main() -> int:
    ap = argparse.ArgumentParser(description="Assert latest nightly CI run for a sha concluded success")
    ap.add_argument("--sha", default="", help="head sha to check (default: current nightly branch head)")
    ap.add_argument("--branch", default="nightly")
    args = ap.parse_args()

    sha = args.sha
    if not sha:
        sha = gh_json([f"repos/{REPO}/branches/{args.branch}"])["commit"]["sha"]
    runs = gh_json(
        [f"repos/{REPO}/actions/runs?branch={args.branch}&per_page=20"]
    )["workflow_runs"]
    matched = [r for r in runs if r["head_sha"] == sha]
    if not matched:
        print(f"FAIL no CI run found for {args.branch}@{sha[:12]}")
        return 1
    run = matched[0]
    print(f"run {run['id']} status={run['status']} conclusion={run.get('conclusion')} sha={sha[:12]}")
    print(run["html_url"])
    if run["status"] != "completed":
        print("FAIL run not completed yet")
        return 1
    if run.get("conclusion") != "success":
        print(f"FAIL conclusion={run.get('conclusion')}")
        return 1
    print("PASS nightly green")
    return 0


if __name__ == "__main__":
    sys.exit(main())
