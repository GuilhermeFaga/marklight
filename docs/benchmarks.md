# Marklight benchmarks

The desktop measurements compare the installed apps. The headless tests used different builds and ran on a different machine. Their binary sizes and timings are not interchangeable.

## Desktop on Wayland

The desktop test launched each profile three times with an isolated `XDG_CONFIG_HOME` on `omarchy-faga` (Core Ultra 5 125H, 15 GiB RAM, 2880×1800 OLED, Hyprland 0.57.2 at 1.8× scale). The Rust build used Rune's CPU-first renderer. The Blood build used a 1368×1692 physical `wl_shm` buffer via `wp_fractional_scale_v1` and `wp_viewporter`.

Memory and CPU readings are from six seconds after launch. Startup measures time until the window appears with a 256 KiB note. In the [README chart](../README.md#blood-vs-rust), memory means private RAM (USS). Each row uses its Rust measurement as the baseline, with change calculated as `(Blood / Rust − 1) × 100%`.

| Profile / Metric | Rust (`marklight`) | Blood `wl_shm` 1.8x (`marklight-blood`) | Ratio |
| --- | ---: | ---: | ---: |
| Installed GUI binary | 26.69 MiB | **1.39 MiB** (1,458,600 B) | **19.2x smaller** |
| Release build (cold / warm) | 172.0 s (cached deps) | **10.27 s / 0.30 s** | **16.7x faster** |
| Idle USS (private RAM) | 26.82 MiB (26.43–26.98) | **3.48 MiB** (3.45–3.52) | **7.7x less** |
| Idle PSS / RSS | 30.05 / 38.58 MiB | **8.22 / 18.94 MiB** | **3.7x / 2.0x less** |
| Idle Threads / CPU@6s | 12 / 6.4% | **1 / 1.3%** | **12x fewer threads** |
| 256 KiB Preview USS | 106.28 MiB (106.28–106.46) | **12.53 MiB** (12.52–12.63) | **8.5x less** |
| 256 KiB Preview PSS / RSS | 110.25 / 119.88 MiB | **17.28 / 28.07 MiB** | **6.4x / 4.3x less** |
| 256 KiB Time-to-map | 2,128.3 ms (2,086.5–2,715.9) | **120.9 ms** (119.8–124.8) | **17.6x faster** |
| 256 KiB CPU@6s | 82.5% | **2.8%** | **29x less CPU** |

Idle/Preview RSS includes the 9.04 MiB physical `1368x1692` ARGB8888 `wl_shm` surface shared with Hyprland (`Shared_Dirty`); zero `wgpu`, `LLVM`, `gallium`, or `vulkan` mappings appear in `/proc/<pid>/smaps`.

## Headless workloads against Rust `20efae8`

Measured on Linux x86_64 (4 cores, Ubuntu 24.04.5 LTS), `rustc 1.99.1` (`opt-level = 3`, `lto = "thin"`, `strip = "debuginfo"`) vs `blood 0.0.21` (`--release --opt 3 --lto thin`), 5 interleaved alternating runs per workload (`errors = 0` on every run):

| Metric / Workload | Rust (`rust`) | Blood (`main`) | Ratio (Rust / Blood) | Limiter |
| --- | ---: | ---: | ---: | --- |
| Full app release binary | 64.8 MiB (67,934,016 B) | 2.46 MiB (2,574,720 B) | **26.4x smaller** | static deps (`rune`/`wgpu` vs `pkg/ui`) |
| Release build time | 172.0 s (cached deps) | 23.38 s cold / 0.78 s warm | **7.4x faster cold** | compiler + LTO |
| `md_live` (50 iters, 256 KiB doc) | 500.2 ms (432.6–525.1) | 1014.0 ms (992.7–1042.8) | 0.49x (Rust 2.03x) | 1-core CPU (99–100%), Blood RSS 12.1 vs 14.2 MB |
| `md_ops` (50 iters, 521 ops/iter) | 17036.5 ms (16551–18073) | 28139.4 ms (26985–28764) | 0.61x (Rust 1.65x) | 1-core CPU (99%) |
| `themes` (50 iters, 40 themes + Omarchy) | 38.3 ms (35.8–42.4) | 68.2 ms (64.8–72.9) | 0.56x (Rust 1.78x) | 1-core CPU (95–98%); 1.36 ms/startup |
| `storage` (5 iters, 500 notes + atomic writes) | 166.6 ms (139.9–200.5) | 188.6 ms (149.9–203.2) | 0.88x (overlap) | ext4 `fsync` + `rename` I/O wait (25–26% CPU) |
| `app_e2e` (5 iters, 500 commands + poll) | 1600.3 ms (1505.4–2062.4) | 1689.3 ms (1510.5–2936.9) | 0.95x (overlap) | ext4 `fsync` + temp workspace I/O (28–29% CPU) |

Checksums match bit-for-bit on `md_ops` (`000000000090b744`), `themes` (`000000000074c336`), `storage` (`00000000007bb588`), and `app_e2e` (`0000000000006365`). On `md_live`, every count except `line_fills` matches identically (`spans=33844`, `strikes=470`, `conceal=11746`, `replacements=6110`, `links=2350`, `images=940`); Blood records per-line fills (`7050`) while Rust records block-level ranges (`940`).

### Run the headless workloads

Use the [release build instructions](../README.md#build-from-source) for the current Blood binary. To build the Rust harness, you also need Cargo, the Rust build dependencies, and a local copy of commit `20efae8`. Run these commands from the repository root with Python 3 and GNU `time` installed:

```sh
ref=$(mktemp -d)
git archive 20efae8 | tar -x -C "$ref"
mkdir -p "$ref/src/bin"
cp bench/rust_bench.rs "$ref/src/bin/marklight_bench.rs"
cargo build --locked --release --manifest-path "$ref/Cargo.toml" --target-dir "$ref/target" --bin marklight_bench
python3 bench/gen_fixtures.py
RUST_BIN="$ref/target/release/marklight_bench" BLOOD_BIN="$PWD/marklight" RUNS=5 bash bench/run_bench.sh
```

The [fixture generator](../bench/gen_fixtures.py) recreates test data under `/tmp/marklight-bench-fixtures`. The [runner](../bench/run_bench.sh) writes results to `/tmp/marklight-bench-results` by default. Running it against today's Blood binary measures the current code, not the earlier `pkg/ui` build in the table.
