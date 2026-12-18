"""Formats `cargo llvm-cov --json` output into a GitHub Markdown coverage summary
for `yelloud-dsp`, `yelloud-endpoints`, and `ui/src-tauri`.

Usage: python scripts/coverage-summary.py <coverage.json> <output.md>
"""

import json
import sys
from pathlib import Path

MARKER = "<!-- yelloud-coverage-report -->"

CRATES = [
    ("yelloud-dsp", "crates/yelloud-dsp/src/"),
    ("yelloud-endpoints", "crates/yelloud-endpoints/src/"),
    ("ui/src-tauri", "ui/src-tauri/src/"),
]


def pct(covered: int, count: int) -> float:
    return 100.0 if count == 0 else (covered / count) * 100.0


def badge(p: float) -> str:
    if p >= 70.0:
        return f"🟢 {p:.1f}%"
    if p >= 40.0:
        return f"🟡 {p:.1f}%"
    return f"🔴 {p:.1f}%"


def normalize(path: str) -> str:
    return path.replace("\\", "/")


def rel_path(full_path: str) -> str:
    norm = normalize(full_path)
    for _, prefix in CRATES:
        idx = norm.find(prefix)
        if idx != -1:
            return norm[idx:]
    return norm


def main() -> None:
    if len(sys.argv) != 3:
        sys.exit("Usage: coverage-summary.py <coverage.json> <output.md>")

    in_path, out_path = Path(sys.argv[1]), Path(sys.argv[2])
    raw = json.loads(in_path.read_text(encoding="utf-8"))
    files = raw["data"][0]["files"]

    buckets: dict[str, list[dict]] = {name: [] for name, _ in CRATES}
    for entry in files:
        norm = normalize(entry["filename"])
        for name, prefix in CRATES:
            if prefix in norm:
                buckets[name].append(entry)
                break

    lines_out = [
        MARKER,
        "## Rust Code Coverage (`cargo-llvm-cov`)",
        "",
        "| Crate | Lines | Regions | Functions |",
        "| --- | ---: | ---: | ---: |",
    ]

    tot_l_cov = tot_l_cnt = 0
    tot_r_cov = tot_r_cnt = 0
    tot_f_cov = tot_f_cnt = 0
    file_rows: list[tuple[float, str, int, int, int, int]] = []

    for name, _ in CRATES:
        l_cov = l_cnt = r_cov = r_cnt = f_cov = f_cnt = 0
        for entry in buckets[name]:
            s = entry["summary"]
            fl_cov, fl_cnt = s["lines"]["covered"], s["lines"]["count"]
            fr_cov, fr_cnt = s["regions"]["covered"], s["regions"]["count"]
            ff_cov, ff_cnt = s["functions"]["covered"], s["functions"]["count"]
            l_cov += fl_cov
            l_cnt += fl_cnt
            r_cov += fr_cov
            r_cnt += fr_cnt
            f_cov += ff_cov
            f_cnt += ff_cnt
            file_rows.append((pct(fl_cov, fl_cnt), rel_path(entry["filename"]), fl_cov, fl_cnt, ff_cov, ff_cnt))

        tot_l_cov += l_cov
        tot_l_cnt += l_cnt
        tot_r_cov += r_cov
        tot_r_cnt += r_cnt
        tot_f_cov += f_cov
        tot_f_cnt += f_cnt

        lines_out.append(
            f"| `{name}` | {badge(pct(l_cov, l_cnt))} ({l_cov}/{l_cnt}) "
            f"| {pct(r_cov, r_cnt):.1f}% ({r_cov}/{r_cnt}) "
            f"| {pct(f_cov, f_cnt):.1f}% ({f_cov}/{f_cnt}) |"
        )

    lines_out.append(
        f"| **Total** | **{badge(pct(tot_l_cov, tot_l_cnt))} ({tot_l_cov}/{tot_l_cnt})** "
        f"| **{pct(tot_r_cov, tot_r_cnt):.1f}% ({tot_r_cov}/{tot_r_cnt})** "
        f"| **{pct(tot_f_cov, tot_f_cnt):.1f}% ({tot_f_cov}/{tot_f_cnt})** |"
    )

    lines_out.extend(
        [
            "",
            "<details>",
            "<summary>Per-file breakdown (sorted by lowest line coverage)</summary>",
            "",
            "| File | Lines | Functions |",
            "| --- | ---: | ---: |",
        ]
    )

    for line_pct, rel, fl_cov, fl_cnt, ff_cov, ff_cnt in sorted(file_rows, key=lambda r: (r[0], r[1])):
        lines_out.append(
            f"| `{rel}` | {line_pct:.1f}% ({fl_cov}/{fl_cnt}) | {pct(ff_cov, ff_cnt):.1f}% ({ff_cov}/{ff_cnt}) |"
        )

    lines_out.extend(["", "</details>", ""])
    out_path.write_text("\n".join(lines_out), encoding="utf-8")
    print(f"Wrote coverage summary to {out_path} ({tot_l_cov}/{tot_l_cnt} lines = {pct(tot_l_cov, tot_l_cnt):.1f}%)")


if __name__ == "__main__":
    main()
