#!/usr/bin/env python3
import json
import pathlib

root = pathlib.Path(__file__).resolve().parent.parent
data = json.loads((root / "formal/transitions.json").read_text(encoding="utf-8"))
states = data["states"]
rows = data["transitions"]
state_code = {s: i for i, s in enumerate(states)}
arms = []
ensures = []
examples = []
for ci, row in enumerate(rows):
    conds = " || ".join(f"state == {state_code[s]}" for s in row["from"])
    arms.append(f"        {ci} => {conds},")
    ensures.append(f"        (cmd == {ci} && result) ==> ({conds}),")
    ensures.append(f"        (cmd == {ci} && ({conds})) ==> result,")
    for si, sname in enumerate(states):
        if sname in row["from"]:
            examples.append(f"    assert!(is_legal({ci}, {si}));")
        else:
            examples.append(f"    assert!(!is_legal({ci}, {si}));")
body = "\n".join(arms)
ens = "\n".join(ensures)
ex = "\n".join(examples)
out = f"""use vstd::prelude::*;

verus! {{

fn main() {{}}

fn is_legal(cmd: u8, state: u8) -> (result: bool)
    ensures
{ens}
        (cmd > {len(rows) - 1}) ==> !result,
{{
    match cmd {{
{body}
        _ => false,
    }}
}}

fn fold_examples()
{{
{ex}
}}

}}
"""
(root / "verus/fold_proof.rs").write_text(out, encoding="utf-8")
print(f"generated verus/fold_proof.rs from {len(rows)} transitions")
