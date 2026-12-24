#!/usr/bin/env python3
"""Deterministic fixture generator for the Marklight benchmark harness.

Produces:
  doc_256k.md             ~256 KiB rich Markdown document
  doc_256k_queries.txt    200 byte offsets + 100 (start, end) selection ranges
  themes_dir/             32 valid Base16 YAML themes + 2 malformed files
  omarchy_root/           mock Omarchy theme tree (modern .lua layout)
  notes_workspace/        500 .md notes, 40 blank .md, 10 dotfiles, 10 .txt, config.toml
"""

import os
import shutil
from pathlib import Path

ROOT = Path("/tmp/marklight-bench-fixtures")


def write(path: Path, data: str | bytes):
    path.parent.mkdir(parents=True, exist_ok=True)
    if isinstance(data, bytes):
        path.write_bytes(data)
    else:
        path.write_text(data, encoding="utf-8")


# --------------------------------------------------------------------------- doc
def build_doc():
    parts: list[str] = []
    pos = 0
    task_offsets: list[int] = []      # byte offset of '[' in `- [ ]` outside fences
    fence_offsets: list[int] = []     # byte offset inside fenced code that holds fake `- [ ]`
    link_offsets: list[int] = []      # byte offset inside real inline link label
    plain_offsets: list[int] = []     # byte offset inside plain paragraph text
    task_ranges: list[tuple[int, int]] = []   # (start, end) on task content lines
    fence_ranges: list[tuple[int, int]] = []  # (start, end) inside fence block
    plain_ranges: list[tuple[int, int]] = []  # (start, end) inside plain paragraph
    task_toggle_offsets: list[int] = []       # first 20 task bracket offsets, in order

    def add(s: str):
        nonlocal pos
        start = pos
        parts.append(s)
        pos += len(s.encode("utf-8"))
        return start

    accents = ["café", "naïve", "résumé", "Über", "señor", "Ångström", "日本語", "emoji 🚀✨🎨"]
    words = [
        "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel",
        "india", "juliet", "kilo", "lima", "mike", "november", "oscar", "papa",
    ]

    def word(i: int) -> str:
        return words[(i * 7 + 3) % len(words)]

    n = 0
    while pos < 262144:
        n += 1
        lvl = (n - 1) % 6 + 1
        add(f"{'#' * lvl} Section {n}: {word(n)} {accents[n % len(accents)]}\n\n")

        # Rich paragraph with formatting and plain text positions.
        p = (
            f"Paragraph {n} mixes **bold {word(n)}**, *italic {word(n + 1)}*, "
            f"~~struck {word(n + 2)}~~, and `inline_code_{n}()` with "
            f"{accents[(n + 1) % len(accents)]} and {accents[(n + 3) % len(accents)]}. "
            f"The quick brown {word(n + 4)} jumps over the lazy {word(n + 5)} "
            f"while the benchmark counts every single byte of this note.\n\n"
        )
        pstart = add(p)
        # plain offset: inside "quick brown" phrase
        rel = p.find("quick brown")
        plain_offsets.append(pstart + len(p[:rel].encode("utf-8")) + 2)
        s = pstart + len(p[: p.find("The quick")].encode("utf-8"))
        e = pstart + len(p[: p.find(" while ") + 4].encode("utf-8"))
        plain_ranges.append((s, e))

        # Nested bullet list.
        add(
            f"- bullet {n} {word(n)}\n"
            f"  - nested {n} **strong** and *soft*\n"
            f"    - deep {n} with `code` and {accents[n % len(accents)]}\n"
            f"- second bullet {n + 1}\n\n"
        )

        # Task list block (outside fences).
        for j in range(3):
            checked = (n + j) % 2 == 0
            mark = "x" if checked else " "
            line = f"- [{mark}] task {n}.{j} {word(n + j)} [{accents[(n + j) % len(accents)]}]\n"
            lstart = add(line)
            bracket = lstart + len("- [".encode("utf-8"))
            task_offsets.append(bracket)
            if len(task_toggle_offsets) < 20:
                task_toggle_offsets.append(bracket)
            content_start = bracket + 2  # just after `[ ]`
            # selection range inside the content, on a UTF-8-safe boundary
            prefix = line[: line.index("task")]
            cs = lstart + len(prefix.encode("utf-8"))
            ce = cs + len(f"task {n}.{j} {word(n + j)}".encode("utf-8"))
            task_ranges.append((cs, ce))
            task_ranges.append((cs, cs))
            task_ranges.append((cs + 2, cs + 6))
            assert content_start > 0
        add("\n")

        # Blockquote.
        add(
            f"> Quote {n}: {word(n + 2)} **emphasized** and "
            f"{accents[(n + 2) % len(accents)]}.\n"
            f"> - quote list item {n}\n>\n"
            f"> Second quote line {n}.\n\n"
        )

        # Inline links and images.
        link_line = (
            f"See [docs {n}](https://example.com/docs/{n}?q={word(n)}) and "
            f"[guide {n}](https://example.com/guide/{n}#{word(n + 1)}) for more.\n"
            f"![diagram {n}](attachments/img-{n}.png)\n"
            f"![chart {n}](attachments/img-{n + 1}.png)\n\n"
        )
        lstart = add(link_line)
        idx = link_line.index(f"docs {n}")
        link_offsets.append(lstart + len(link_line[:idx].encode("utf-8")) + 1)
        idx2 = link_line.index(f"guide {n}")
        link_offsets.append(lstart + len(link_line[:idx2].encode("utf-8")) + 2)

        # Fenced code block with fake checkboxes and links inside (fence skipping test).
        fence = (
            f"```python\n"
            f"# fake fence {n} should be skipped\n"
            f"items = [\n"
            f"    '- [ ] not a task {n}',\n"
            f"    '- [x] also not a task {n}',\n"
            f"    '[not a link](https://example.com/fake/{n})',\n"
            f"    '![not an image](attachments/fake-{n}.png)',\n"
            f"]\n"
            f"def bench_{n}(x):\n"
            f"    return x + {n}\n"
            f"```\n\n"
        )
        fstart = add(fence)
        fidx = fence.index("- [ ] not a task")
        fence_offsets.append(fstart + len(fence[:fidx].encode("utf-8")) + 4)
        fs = fstart + len(fence[:fidx].encode("utf-8"))
        fe = fs + len(f"- [ ] not a task {n}".encode("utf-8"))
        fence_ranges.append((fs, fe))

        # Horizontal rule + closing paragraph.
        add("---\n\n")
        add(
            f"Closing paragraph {n}: {word(n + 6)} &amp; {accents[(n + 4) % len(accents)]} "
            f"with *emphasis {n}* and **weight {n}**.\n\n"
        )

    doc = "".join(parts)
    data = doc.encode("utf-8")
    assert len(data) >= 262144, len(data)

    # ---- queries: exactly 200 offsets (50 each kind) and 100 ranges.
    offsets = []
    for i in range(200):
        kind = i % 4
        slot = i // 4
        if kind == 0:
            offsets.append(task_offsets[slot % len(task_offsets)])
        elif kind == 1:
            offsets.append(fence_offsets[slot % len(fence_offsets)])
        elif kind == 2:
            offsets.append(link_offsets[slot % len(link_offsets)])
        else:
            offsets.append(plain_offsets[slot % len(plain_offsets)])

    ranges = []
    for i in range(100):
        kind = i % 5
        slot = i // 5
        if kind in (0, 1, 2):
            ranges.append(task_ranges[(slot * 3 + kind) % len(task_ranges)])
        elif kind == 3:
            ranges.append(fence_ranges[slot % len(fence_ranges)])
        else:
            ranges.append(plain_ranges[slot % len(plain_ranges)])

    for off in offsets:
        assert 0 <= off < len(data), off
    for s, e in ranges:
        assert 0 <= s <= e <= len(data), (s, e)
        # UTF-8 character boundaries
        assert data[:s].decode("utf-8", "ignore") is not None
        assert (s == 0 or (data[s] & 0xC0) != 0x80), s
        assert (e == len(data) or (data[e] & 0xC0) != 0x80), e

    # Flat line-oriented format, parseable without any JSON dependency.
    q = ["# marklight bench queries v1"]
    for off in offsets:
        q.append(f"offset {off}")
    for s, e in ranges:
        q.append(f"range {s} {e}")
    for off in task_toggle_offsets[:20]:
        q.append(f"toggle {off}")
    write(ROOT / "doc_256k.md", data)
    write(ROOT / "doc_256k_queries.txt", "\n".join(q) + "\n")
    return len(data), len(offsets), len(ranges)


# ------------------------------------------------------------------------ themes
def build_themes():
    d = ROOT / "themes_dir"
    if d.exists():
        shutil.rmtree(d)
    d.mkdir(parents=True)

    # 32 valid themes: ids dropin-01 .. dropin-32, alternating dark/light,
    # alternating flat and nested palette formats.
    for i in range(1, 33):
        idx = i - 1
        dark = idx % 2 == 0
        if dark:
            base = [0x10 + (idx * 3) % 0x18, 0x14 + (idx * 5) % 0x18, 0x18 + (idx * 7) % 0x18]
            fg = [0xE0 + idx % 0x18, 0xE4 + idx % 0x10, 0xE8 + idx % 0x0C]
        else:
            base = [0xE8 + idx % 0x10, 0xEC + idx % 0x08, 0xF0 + idx % 0x0A]
            fg = [0x20 + idx % 0x18, 0x24 + idx % 0x18, 0x28 + idx % 0x18]

        def clamp(v):
            return max(0, min(255, v))

        palette = []
        for k in range(16):
            if k == 0:
                c = base
            elif k == 1:
                c = [clamp(v + (8 if dark else -8)) for v in base]
            elif k == 5:
                c = fg
            elif k == 4:
                c = [clamp((b + f) // 2) for b, f in zip(base, fg)]
            else:
                # deterministic vivid accent colors
                c = [
                    clamp((idx * 37 + k * 53 + 40) % 256),
                    clamp((idx * 61 + k * 29 + 90) % 256),
                    clamp((idx * 17 + k * 71 + 140) % 256),
                ]
            palette.append("%02x%02x%02x" % tuple(clamp(v) for v in c))

        nested = (idx % 3 == 1)
        lines = ["# Generated Base16 theme for marklight benchmarks"]
        if nested:
            lines.append('system: "base16"')
            lines.append(f"scheme: \"Dropin {i:02d}\"  # display name")
            lines.append("author: 'Bench Fixture' # author")
            lines.append("palette:")
            for k in range(16):
                val = palette[k]
                if k % 4 == 0:
                    lines.append(f"  base{k:02X}: '{val}' # slot {k}")
                elif k % 4 == 1:
                    lines.append(f"  base{k:02X}: \"{val}\"")
                elif k % 4 == 2:
                    lines.append(f"  base{k:02X}: {val}  # unquoted with comment")
                else:
                    lines.append(f"  base{k:02X}: #{val}" if False else f"  base{k:02X}: '{val}'")
        else:
            lines.append(f"scheme: Dropin {i:02d}")
            lines.append("author: Bench Fixture")
            lines.append("system: base16")
            for k in range(16):
                val = palette[k]
                if k % 3 == 0:
                    lines.append(f"base{k:02X}: '{val}' # flat slot {k}")
                elif k % 3 == 1:
                    lines.append(f'base{k:02X}: "{val}"')
                else:
                    lines.append(f"base{k:02X}: {val}")
        write(d / f"dropin-{i:02d}.yaml", "\n".join(lines) + "\n")

    # 2 intentionally malformed YAML files (error-isolation path).
    bad_missing = ["scheme: Broken Missing", "author: Bench Fixture"]
    for k in range(15):  # omits base0F
        bad_missing.append(f"base{k:02X}: '{k:02x}{k:02x}{k:02x}'")
    write(d / "broken-missing.yaml", "\n".join(bad_missing) + "\n")

    bad_hex = ["scheme: Broken Hex", "author: Bench Fixture"]
    for k in range(16):
        val = "zzzzzz" if k == 3 else f"{k:02x}{k:02x}{k:02x}"
        bad_hex.append(f"base{k:02X}: '{val}'")
    write(d / "broken-hex.yaml", "\n".join(bad_hex) + "\n")


# ----------------------------------------------------------------------- omarchy
def build_omarchy():
    root = ROOT / "omarchy_root"
    if root.exists():
        shutil.rmtree(root)
    state = root / "state"
    config = root / "config"
    install = root / "install"
    theme = state / "omarchy/current/theme"

    write(state / "omarchy/current/theme.name", "tea-house\n")

    colors = '''# Omarchy mock theme: semantic + legacy keys, gradients, rgb/rgba/0x forms
mode = "dark"
background = "#101418"
foreground = "#eef2f5"
accent = "rgba(aabbccff)"
selection = "#223344"
muted = "rgb(110, 120, 130)"
active_tab_background = "#1a2028"
dark_background = "0xff0c0f12"
light_foreground = "#dde3e8"
bright_foreground = "rgb(100%, 100%, 100%)"
red = "#ff0000"
green = "rgb(0, 255, 0)"
yellow = "rgb(100%, 90%, 0%)"
blue = "0xff00aaff"
cyan = "#00ffff"
magenta = "#ff00ff"
orange = "rgb(255, 136, 0)"
brown = "#884400"
# legacy aliases kept for compatibility (unused when semantic key exists)
color0 = "#000000"
color1 = "#010101"
color2 = "#020202"
color3 = "#030303"
color4 = "#040404"
color5 = "#050505"
color6 = "#060606"
color7 = "#070707"
color8 = "#080808"
color15 = "#0f0f0f"
# gradient colors: first token wins
active_border_color = "#112233 #445566 45deg"
hyprland_active_border = "0xffa8b0c0 rgb(10,20,300,0.5) accent -12.5deg"
'''
    write(theme / "colors.toml", colors)

    shell = '''# Omarchy shell token fixture
[controls]
normal-border = "0xffffffff rgb(10,20,300,0.5) 45deg"
normal-border-alpha = 0.35
normal-border-width = 2
hover-cursor-fill-alpha = 0.1
selected-fill-alpha = 0.2

[popups]
border-width = 3

[hyprland]
active-border = "#112233"
extra = "ignored"
'''
    write(theme / "shell.toml", shell)

    # Theme-level Hyprland Lua (overridden later by install/user/toggles).
    # Note: "--" starts a Lua comment; "local x = ..." variables expand by name.
    theme_lua = '''-- default geometry from the theme
local border_radius = "8"
local accent_border = "#556677"
hl.config({ decoration = { rounding = 6 }, general = { border_size = 2 } })
hl.config({ decoration = { rounding = border_radius } })
hl.config({ general = { col = { active_border = accent_border } } })
'''
    write(theme / "hyprland.lua", theme_lua)

    install_lua = '''-- install defaults
local default_rounding = "4"
hl.config({ decoration = { rounding = default_rounding }, general = { border_size = 2 } })
hl.config({ general = { active_border = "#223344" } })
'''
    write(install / "default/hypr/looknfeel.lua", install_lua)

    user_lua = '''-- user overrides
local user_rounding = "10"
local user_border = "4"
local user_active = "rgb(120, 130, 140)"
hl.config({ decoration = { rounding = user_rounding }, general = { border_size = user_border } })
hl.config({ general = { active_border = user_active } })
'''
    write(config / "hypr/looknfeel.lua", user_lua)

    # 16 toggle files, sorted lexicographically 01..16; later ones override earlier.
    toggles = state / "omarchy/toggles/hypr"
    toggle_scripts = [
        'hl.config({ decoration = { rounding = 12 } })',
        'hl.config({ decoration = { rounding = 11 } })',
        'hl.config({ general = { border_size = 3 } })',
        'hl.config({ decoration = { rounding = 9 } })',
        'hl.config({ general = { active_border = "#123456" } })',
        'hl.config({ decoration = { rounding = 7 } })',
        'hl.config({ general = { border_size = 5 } })',
        'local t8 = "6"\nhl.config({ decoration = { rounding = t8 } })',
        'hl.config({ decoration = { rounding = 5 } })',
        'hl.config({ general = { border_size = 6 } })',
        'hl.config({ decoration = { rounding = 4 } })',
        'hl.config({ general = { active_border = "rgb(90, 100, 110)" } })',
        'hl.config({ decoration = { rounding = 3 } })',
        'hl.config({ general = { border_size = 7 } })',
        'hl.config({ decoration = { rounding = 2 } })',
        '-- final toggle wins\nlocal final_rounding = "12"\nlocal final_border = "5"\nlocal final_active = "0xff778899"\nhl.config({ decoration = { rounding = final_rounding }, general = { border_size = final_border } })\nhl.config({ general = { active_border = final_active } })',
    ]
    for i, body in enumerate(toggle_scripts, start=1):
        write(toggles / f"{i:02d}-toggle.lua", body.strip() + "\n")


# ------------------------------------------------------------------------ notes
def build_notes():
    d = ROOT / "notes_workspace"
    if d.exists():
        shutil.rmtree(d)
    d.mkdir(parents=True)

    base_ts = 1735000000  # fixed epoch seconds for deterministic mtimes

    for i in range(1, 501):
        target = 1024 + (i * 137) % 7001  # 1 KiB .. 8 KiB
        lines = [f"# Note {i:03d}\n\n"]
        lines.append(
            f"Deterministic note {i} for marklight benchmarks: **bold**, *italic*, "
            f"~~strike~~, `code`, café ☕ and 日本語.\n\n"
        )
        lines.append("- [ ] first task item\n- [x] second task item\n- plain bullet\n  - nested\n\n")
        lines.append(f"[link {i}](https://example.com/note/{i})\n\n")
        lines.append(f"![img](attachments/img-{i}.png)\n\n")
        lines.append(f"> Quote block for note {i}.\n\n")
        lines.append("```\n- [ ] fenced fake task\nnot a link: [x](https://example.com/fake)\n```\n\n")
        k = 0
        while sum(len(l.encode("utf-8")) for l in lines) < target:
            k += 1
            lines.append(
                f"Line {k} of note {i}: the quick brown fox jumps over the lazy dog "
                f"while alphabetic words {' '.join(['word'] * (k % 12 + 3))} fill the page.\n"
            )
        content = "".join(lines)
        if len(content.encode("utf-8")) > target:
            # trim on a newline boundary while staying >= target
            b = content.encode("utf-8")
            cut = b.rfind(b"\n", 0, len(b))
            if cut > target:
                content = b[: cut + 1].decode("utf-8")
        p = d / f"note-{i:03d}.md"
        write(p, content)
        ts = base_ts + i * 10
        os.utime(p, (ts, ts))

    # 40 blank / whitespace-only markdown files (ignored by scan_notes).
    for i in range(1, 41):
        p = d / f"blank-{i:02d}.md"
        body = "" if i % 3 == 0 else ("\n" * (i % 7 + 1)) + " " * (i % 5) + ("\t\n" if i % 2 else "")
        write(p, body)
        ts = base_ts + i
        os.utime(p, (ts, ts))

    # 10 dotfiles (ignored by scan_notes).
    for i in range(1, 11):
        p = d / f".hidden-{i:02d}.md"
        write(p, f"# Hidden note {i}\n\nShould be ignored by scan_notes.\n")
        os.utime(p, (base_ts - i, base_ts - i))

    # 10 .txt files (ignored by scan_notes).
    for i in range(1, 11):
        p = d / f"misc-{i:02d}.txt"
        write(p, f"Plain text attachment {i} — not a markdown note.\n")
        os.utime(p, (base_ts - 100 - i, base_ts - 100 - i))

    # config.toml: 30 archived paths and 5 open tabs.
    archived = [f"/tmp/marklight-bench-fixtures/notes_workspace/note-{i:03d}.md" for i in range(471, 501)]
    archived_toml = "\n".join(f'    "{p}",' for p in archived)
    open_tabs = [f"note-{i:03d}.md" for i in range(1, 6)]
    open_toml = ", ".join(f'"{t}"' for t in open_tabs)
    config = f'''base_dir = "/tmp/marklight-bench-fixtures/notes_workspace"
theme = "catppuccin-mocha"
follow_omarchy = true
sidebar_collapsed = false
default_mode = "preview"
open_tabs = [{open_toml}]
active_tab = "note-001.md"
archived_files = [
{archived_toml}
]
'''
    write(d / "config.toml", config)


def main():
    ROOT.mkdir(parents=True, exist_ok=True)
    doc_bytes, n_off, n_rng = build_doc()
    build_themes()
    build_omarchy()
    build_notes()
    print(f"doc_256k.md: {doc_bytes} bytes; queries: {n_off} offsets, {n_rng} ranges")
    print("fixtures written to", ROOT)


if __name__ == "__main__":
    main()
