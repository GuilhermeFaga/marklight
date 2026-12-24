#!/usr/bin/env bash
# Reproducible interleaved A/B benchmark runner: Marklight Rust reference vs Blood rewrite.
#
# Usage:
#   RUNS=5 bash bench/run_bench.sh
#
# Environment overrides:
#   RUNS       paired runs per workload (default: 5)
#   FIXTURES   fixture directory (default: /tmp/marklight-bench-fixtures)
#   RUST_BIN   Rust reference benchmark binary
#   BLOOD_BIN  Blood benchmark binary
#   OUT_DIR    directory for raw JSON/CSV/Markdown artifacts
set -euo pipefail

RUNS="${RUNS:-5}"
FIXTURES="${FIXTURES:-/tmp/marklight-bench-fixtures}"
RUST_BIN="${RUST_BIN:-/tmp/marklight-rust-target/release/marklight_bench}"
BLOOD_BIN="${BLOOD_BIN:-/tmp/marklight-blood-app}"
BLOOD_PREFIX="${BLOOD_PREFIX:---bench}"
OUT_DIR="${OUT_DIR:-/tmp/marklight-bench-results}"

WORKLOADS=(md_live md_ops themes storage app_e2e)

die() { echo "run_bench: $*" >&2; exit 2; }

[[ "$RUNS" =~ ^[0-9]+$ ]] && [ "$RUNS" -ge 1 ] || die "RUNS must be a positive integer"
[ -x "$RUST_BIN" ] || die "RUST_BIN is not executable: $RUST_BIN"
[ -x "$BLOOD_BIN" ] || die "BLOOD_BIN is not executable: $BLOOD_BIN"
[ -d "$FIXTURES" ] || die "FIXTURES is not a directory: $FIXTURES"

mkdir -p "$OUT_DIR"
RAW_TSV="$OUT_DIR/runs.tsv"
printf 'workload\titers\trun\timpl\torder\telapsed_ms\tops_per_sec\tchecksum\terrors\trss_kb\n' > "$RAW_TSV"

HOST_TXT="$OUT_DIR/host.txt"
{
  echo "date_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "uname: $(uname -a)"
  echo "nproc: $(nproc 2>/dev/null || echo unknown)"
  echo "uptime: $(uptime 2>/dev/null || echo unknown)"
  echo "rustc: $(rustc --version 2>/dev/null || echo unavailable)"
  echo "blood: $(blood --version 2>/dev/null || echo unavailable)"
  echo "runs: $RUNS"
  echo "fixtures: $FIXTURES"
  echo "rust_bin: $RUST_BIN"
  echo "blood_bin: $BLOOD_BIN"
  echo "rust_bin_size_bytes: $(stat -c %s "$RUST_BIN" 2>/dev/null || echo unknown)"
  echo "blood_bin_size_bytes: $(stat -c %s "$BLOOD_BIN" 2>/dev/null || echo unknown)"
  echo "rust_bin_sha256: $(sha256sum "$RUST_BIN" 2>/dev/null | awk '{print $1}' || echo unknown)"
  echo "blood_bin_sha256: $(sha256sum "$BLOOD_BIN" 2>/dev/null | awk '{print $1}' || echo unknown)"
} > "$HOST_TXT"
cat "$HOST_TXT"

run_one() {
  local impl="$1" bin="$2" workload="$3" run="$4" order="$5"
  local out_file="$OUT_DIR/.stdout.$$" time_file="$OUT_DIR/.time.$$" err_file="$OUT_DIR/.stderr.$$"
  rm -f "$out_file" "$time_file" "$err_file"
  local cmd=("$bin")
  if [ "$impl" = "blood" ] && [ -n "$BLOOD_PREFIX" ]; then
    cmd+=("$BLOOD_PREFIX")
  fi
  cmd+=("$workload" "$FIXTURES")
  if ! /usr/bin/time -v -o "$time_file" "${cmd[@]}" >"$out_file" 2>"$err_file"; then
    cat "$err_file" >&2
    die "$impl $workload run $run failed"
  fi
  local line
  line="$(grep -E '^BENCH ' "$out_file" | tail -n 1 || true)"
  if [ -z "$line" ]; then
    cat "$err_file" >&2
    die "no BENCH line from $impl $workload run $run"
  fi
  local rss_kb
  rss_kb="$(awk -F: '/Maximum resident set size/{gsub(/^[ \t]+/, "", $2); print $2}' "$time_file" | tr -d ' ')"
  [ -n "$rss_kb" ] || rss_kb=0
  python3 - "$line" "$workload" "$impl" "$run" "$order" "$rss_kb" <<'PY' >> "$RAW_TSV"
import sys
line, workload, impl, run, order, rss = sys.argv[1:7]
fields = {}
for tok in line.split():
    if "=" in tok:
        k, v = tok.split("=", 1)
        fields[k] = v
if fields.get("workload") != workload:
    raise SystemExit(f"workload mismatch: {fields.get('workload')} != {workload}")
if fields.get("errors") is None:
    raise SystemExit("missing errors field")
print("\t".join([
    workload,
    fields.get("iters", ""),
    run,
    impl,
    order,
    fields.get("elapsed_ms", ""),
    fields.get("ops_per_sec", ""),
    fields.get("checksum", ""),
    fields.get("errors", ""),
    rss,
]))
PY
  rm -f "$out_file" "$time_file" "$err_file"
}

for workload in "${WORKLOADS[@]}"; do
  for ((run = 1; run <= RUNS; run++)); do
    if (( run % 2 == 1 )); then
      run_one rust "$RUST_BIN" "$workload" "$run" "rust-first"
      run_one blood "$BLOOD_BIN" "$workload" "$run" "rust-first"
    else
      run_one blood "$BLOOD_BIN" "$workload" "$run" "blood-first"
      run_one rust "$RUST_BIN" "$workload" "$run" "blood-first"
    fi
  done
done

# Aggregate, verify errors/checksum parity, emit Markdown + JSON + CSV.
python3 - "$RAW_TSV" "$OUT_DIR" "$HOST_TXT" <<'PY'
import csv, json, statistics, sys
from collections import defaultdict
from pathlib import Path

raw_path, out_dir, host_path = sys.argv[1:4]
raw_path = Path(raw_path)
out_dir = Path(out_dir)
workloads = ["md_live", "md_ops", "themes", "storage", "app_e2e"]

rows = []
with raw_path.open() as f:
    reader = csv.DictReader(f, delimiter="\t")
    for r in reader:
        r["run"] = int(r["run"])
        r["iters"] = int(r["iters"])
        r["elapsed_ms"] = float(r["elapsed_ms"])
        r["ops_per_sec"] = float(r["ops_per_sec"])
        r["errors"] = int(r["errors"])
        r["rss_kb"] = int(r["rss_kb"])
        rows.append(r)

errors_nonzero = [r for r in rows if r["errors"] != 0]
by_impl = defaultdict(list)
for r in rows:
    by_impl[(r["workload"], r["impl"])].append(r)

def stats(vals):
    return {
        "median": statistics.median(vals),
        "min": min(vals),
        "max": max(vals),
        "mean": sum(vals) / len(vals),
    }

summary = []
for w in workloads:
    entry = {"workload": w}
    for impl in ("rust", "blood"):
        rs = by_impl.get((w, impl), [])
        if not rs:
            raise SystemExit(f"missing {impl} rows for {w}")
        entry[impl] = {
            "runs": len(rs),
            "iters": rs[0]["iters"],
            "elapsed_ms": stats([r["elapsed_ms"] for r in rs]),
            "ops_per_sec": stats([r["ops_per_sec"] for r in rs]),
            "rss_kb": stats([r["rss_kb"] for r in rs]),
            "checksums": sorted({r["checksum"] for r in rs}),
            "errors_total": sum(r["errors"] for r in rs),
        }
    entry["speedup_rust_over_blood"] = (
        entry["rust"]["elapsed_ms"]["median"] / entry["blood"]["elapsed_ms"]["median"]
        if entry["blood"]["elapsed_ms"]["median"] > 0 else None
    )
    entry["checksum_match"] = (
        len(entry["rust"]["checksums"]) == 1
        and len(entry["blood"]["checksums"]) == 1
        and entry["rust"]["checksums"][0] == entry["blood"]["checksums"][0]
    )
    entry["checksum_median_match"] = (
        entry["rust"]["checksums"] == entry["blood"]["checksums"]
    )
    summary.append(entry)

host_text = Path(host_path).read_text() if Path(host_path).exists() else ""
host = {}
for line in host_text.splitlines():
    if ": " in line:
        k, v = line.split(": ", 1)
        host[k] = v

payload = {
    "host": host,
    "runs": len({r["run"] for r in rows}),
    "errors_nonzero_count": len(errors_nonzero),
    "errors_zero_all_runs": len(errors_nonzero) == 0,
    "workloads": summary,
    "raw": rows,
}
(out_dir / "results.json").write_text(json.dumps(payload, indent=2) + "\n")

with (out_dir / "raw_runs.csv").open("w", newline="") as f:
    w = csv.DictWriter(f, fieldnames=["workload", "iters", "run", "impl", "order", "elapsed_ms", "ops_per_sec", "checksum", "errors", "rss_kb"])
    w.writeheader()
    w.writerows(rows)

with (out_dir / "summary.csv").open("w", newline="") as f:
    w = csv.writer(f)
    w.writerow(["workload", "rust_median_ms", "blood_median_ms", "speedup_rust_over_blood", "rust_min_ms", "rust_max_ms", "blood_min_ms", "blood_max_ms", "rust_median_rss_kb", "blood_median_rss_kb", "rust_checksum", "blood_checksum", "checksum_match", "errors_zero_all"])
    for e in summary:
        w.writerow([
            e["workload"],
            f"{e['rust']['elapsed_ms']['median']:.3f}",
            f"{e['blood']['elapsed_ms']['median']:.3f}",
            f"{e['speedup_rust_over_blood']:.3f}" if e["speedup_rust_over_blood"] is not None else "",
            f"{e['rust']['elapsed_ms']['min']:.3f}",
            f"{e['rust']['elapsed_ms']['max']:.3f}",
            f"{e['blood']['elapsed_ms']['min']:.3f}",
            f"{e['blood']['elapsed_ms']['max']:.3f}",
            f"{e['rust']['rss_kb']['median']:.0f}",
            f"{e['blood']['rss_kb']['median']:.0f}",
            ",".join(e["rust"]["checksums"]),
            ",".join(e["blood"]["checksums"]),
            "yes" if e["checksum_match"] else "no",
            "yes" if e["rust"]["errors_total"] == 0 and e["blood"]["errors_total"] == 0 else "no",
        ])

lines = []
lines.append("# Marklight Rust vs Blood benchmark")
lines.append("")
lines.append(f"- Runs per workload: {payload['runs']} (interleaved Rust/Blood, order alternates each pair)")
lines.append(f"- Fixtures: `{host.get('fixtures', '')}`")
lines.append(f"- Rust binary: `{host.get('rust_bin', '')}` ({host.get('rust_bin_size_bytes', '?')} bytes)")
lines.append(f"- Blood binary: `{host.get('blood_bin', '')}` ({host.get('blood_bin_size_bytes', '?')} bytes)")
lines.append("")
lines.append("## Host")
lines.append("")
lines.append("```text")
lines.append(host_text.rstrip())
lines.append("```")
lines.append("")
lines.append("## Results")
lines.append("")
lines.append("| Workload | Rust median ms | Blood median ms | Speedup (Rust/Blood) | Rust min–max ms | Blood min–max ms | Rust RSS MB | Blood RSS MB | Rust checksum | Blood checksum | Checksum match | Errors |")
lines.append("|---|---:|---:|---:|---:|---:|---:|---:|---|---|---|---|")
for e in summary:
    rm = e["rust"]["elapsed_ms"]
    bm = e["blood"]["elapsed_ms"]
    speed = f"{e['speedup_rust_over_blood']:.2f}x" if e["speedup_rust_over_blood"] is not None else "n/a"
    lines.append(
        f"| {e['workload']} | {rm['median']:.3f} | {bm['median']:.3f} | {speed} | "
        f"{rm['min']:.3f}–{rm['max']:.3f} | {bm['min']:.3f}–{bm['max']:.3f} | "
        f"{e['rust']['rss_kb']['median']/1024:.1f} | {e['blood']['rss_kb']['median']/1024:.1f} | "
        f"`{','.join(e['rust']['checksums'])}` | `{','.join(e['blood']['checksums'])}` | "
        f"{'yes' if e['checksum_match'] else '**NO**'} | "
        f"{'ok' if e['rust']['errors_total'] == 0 and e['blood']['errors_total'] == 0 else '**NONZERO**'} |"
    )
lines.append("")
lines.append(f"- Errors == 0 on every run: **{'yes' if payload['errors_zero_all_runs'] else 'NO'}**")
lines.append("")
md = "\n".join(lines) + "\n"
(out_dir / "summary.md").write_text(md)
print(md)
if not payload["errors_zero_all_runs"]:
    sys.exit(1)
PY

echo "Artifacts written to $OUT_DIR (results.json, raw_runs.csv, summary.csv, summary.md, host.txt, runs.tsv)"
