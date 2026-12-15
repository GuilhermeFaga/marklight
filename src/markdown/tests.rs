use super::*;

const C: ThemeColors = ThemeColors {
    is_dark: true,
    editor_bg: [0; 3],
    sidebar_bg: [0; 3],
    tab_bar_bg: [0; 3],
    active_tab_bg: [0; 3],
    hover_bg: [0; 3],
    selection_bg: [0; 3],
    border: [0; 3],
    border_strong: [1; 3],
    text_muted: [2; 3],
    text_primary: [3; 3],
    text_strong: [4; 3],
    text_high: [5; 3],
    danger: [6; 3],
    list_marker: [7; 3],
    heading: [8; 3],
    code_fg: [9; 3],
    code_bg: [10; 3],
    quote_rule: [11; 3],
    accent: [12; 3],
    italic_accent: [13; 3],
    archived_badge: [14; 3],
    strike: [15; 3],
};

fn preview(s: &str) -> LiveDecorations {
    compute_live_decorations(s, usize::MAX..=usize::MAX, &C)
}
fn span<'a>(s: &str, spans: &'a [Span], fragment: &str) -> &'a Span {
    spans
        .iter()
        .find(|p| &s[p.start as usize..p.end as usize] == fragment)
        .unwrap_or_else(|| panic!("no span for {fragment:?} in {s:?}"))
}

#[test]
fn pointer_targets_follow_source_on_active_and_inactive_lines() {
    let s = "- [ ] [café](a)\r\n- [x] 🙂 [β](b) [](empty)\n```\n- [ ] [no](c)\n```";
    for active in 0..=1 {
        let live = compute_live_decorations(s, active..=active, &C);
        let targets: Vec<_> = live
            .links
            .iter()
            .map(|l| &s[l.start as usize..l.end as usize])
            .collect();
        assert_eq!(targets, ["- [ ] ", "café", "- [x] ", "β"]);
        assert!(live.links.windows(2).all(|w| w[0].end <= w[1].start));
        let (pairs, _) = live.links.as_chunks::<2>();
        for pair in pairs {
            assert_eq!(pair[0].role, "checkbox");
            assert_eq!(pair[0].id, format!("task:{}", pair[0].start + 2));
            assert_eq!(pair[0].label.as_deref(), Some("Toggle checkbox"));
        }
        assert_eq!(live.links[1].href.as_deref(), Some("a"));
        assert_eq!(live.links[3].href.as_deref(), Some("b"));
    }
}

#[test]
fn image_widgets_anchor_to_the_final_source_line() {
    let s = "🙂 ![alt](attachments/pic.png) 尾\r\n![](<attachments/my pic.png>)\r\n```\r\n![not](an-image)\r\n```\r\n![**猫** `🐈`\n夜](cat.png)";
    let live = preview(s);
    assert_eq!(live.images.len(), 3);
    for (image, (markdown, alt, src, end)) in live.images.iter().zip([
        (
            "![alt](attachments/pic.png)",
            "alt",
            "attachments/pic.png",
            s.find('\r').unwrap(),
        ),
        (
            "![](<attachments/my pic.png>)",
            "",
            "attachments/my pic.png",
            s.find("\r\n```").unwrap(),
        ),
        ("![**猫** `🐈`\n夜](cat.png)", "猫 🐈夜", "cat.png", s.len()),
    ]) {
        assert_eq!(&s[image.range.clone()], markdown);
        assert_eq!(image.alt, alt);
        assert_eq!(image.src, src);
        assert_eq!(image.line_end, end);
        assert!(s.is_char_boundary(image.line_end));
        assert_eq!(
            span(s, &live.spans, markdown).color,
            Some(rgb(C.text_muted))
        );
    }
    assert!(live.conceal.is_empty());
    for spans in [
        compute_raw_spans(s, &C),
        compute_live_decorations(s, 1..=1, &C).spans,
    ] {
        assert_eq!(
            span(s, &spans, "attachments/my pic.png").color,
            Some(rgb(C.accent))
        );
    }
}

#[test]
fn checkbox_hits_only_the_rendered_marker() {
    for (indent, marker, next) in [
        ("", "- [ ] ", true),
        ("", "- [x] ", false),
        ("", "* [X] ", false),
        ("  ", "+ [ ] ", true),
        ("\t", "-\t[~] ", true),
    ] {
        let prefix = "Olá 🚀\r\n\r\n";
        let s = format!("{prefix}{indent}{marker}猫\r\n");
        let start = prefix.len() + indent.len();
        let bracket = s.find('[').unwrap();
        for byte in 0..=s.len() {
            let expected = (start..start + marker.len())
                .contains(&byte)
                .then_some((bracket, next));
            assert_eq!(task_checkbox_at_byte(&s, byte), expected, "{s:?} at {byte}");
        }
    }
    assert_eq!(task_checkbox_at_byte("- [ ]\r\n", 4), Some((2, true)));
    assert_eq!(task_checkbox_at_byte("- [ ]  text", 6), None);
    assert_eq!(task_checkbox_at_byte("- [ ]", usize::MAX), None);
    for s in [
        "- [ ]text",
        "-[ ] text",
        "- [?] text",
        "```\n- [ ] text\n```",
        "~~~\n- [ ] text",
    ] {
        assert_eq!(task_checkbox_at_byte(s, s.find('[').unwrap()), None);
    }
}

#[test]
fn checkbox_updates_preserve_unicode_and_reject_stale_offsets() {
    let original = "🚀\r\n- [ ] café [?]";
    let mut s = original.to_owned();
    let bracket = s.find('[').unwrap();
    assert!(toggle_task_checkbox(&mut s, bracket, true));
    assert_eq!(s, "🚀\r\n- [x] café [?]");
    assert_eq!(s.len(), original.len());
    assert!(toggle_task_checkbox(&mut s, bracket, false));
    for bad in [
        1,
        bracket + 1,
        s.rfind('[').unwrap(),
        s.len() - 1,
        s.len(),
        usize::MAX,
    ] {
        assert!(!toggle_task_checkbox(&mut s, bad, true));
    }
    assert_eq!(s, original);
}

fn applied_task_enter(src: &str, sel: Range<usize>) -> Option<(String, usize)> {
    let plan = task_enter(src, sel.start, sel.end)?;
    let mut out = src.to_owned();
    assert_eq!(plan.caret, plan.range.start + plan.insert.len());
    out.replace_range(plan.range, &plan.insert);
    Some((out, plan.caret))
}

#[test]
fn enter_on_a_task_continues_the_checklist_with_the_same_prefix() {
    for (src, expected) in [
        ("- [ ] one", "- [ ] one\n- [ ] "),
        ("- [x] done", "- [x] done\n- [ ] "),
        ("* [X] café 🚀", "* [X] café 🚀\n* [ ] "),
        ("  + [~] tarefa", "  + [~] tarefa\n  + [ ] "),
        ("\t- [ ] a", "\t- [ ] a\n\t- [ ] "),
    ] {
        let (out, caret) = applied_task_enter(src, src.len()..src.len()).unwrap();
        assert_eq!(out, expected, "{src:?}");
        assert_eq!(caret, out.len(), "{src:?}");
    }
}

#[test]
fn enter_on_a_task_splits_at_caret_and_selection_preserving_unicode() {
    let src = "- [x] hello world";
    let at = src.find('w').unwrap();
    let (out, caret) = applied_task_enter(src, at..at).unwrap();
    assert_eq!(out, "- [x] hello \n- [ ] world");
    assert_eq!(caret, out.find("world").unwrap());

    let src = "- [ ] café 🚀 fim";
    let at = src.find("fim").unwrap();
    let (out, caret) = applied_task_enter(src, at..at).unwrap();
    assert_eq!(out, "- [ ] café 🚀 \n- [ ] fim");
    assert_eq!(caret, out.find("fim").unwrap());

    let src = "- [ ] olá mundo";
    let start = src.find("mundo").unwrap();
    let (out, caret) = applied_task_enter(src, start..src.len()).unwrap();
    assert_eq!(out, "- [ ] olá \n- [ ] ");
    assert_eq!(caret, out.len());
}

#[test]
fn enter_on_an_empty_task_exits_the_checklist() {
    for src in ["- [ ] ", "  - [x] ", "- [~]   "] {
        let (out, caret) = applied_task_enter(src, src.len()..src.len()).unwrap();
        assert_eq!(out, "", "{src:?}");
        assert_eq!(caret, 0, "{src:?}");
    }
    let src = "before\n  - [ ] \nafter";
    let at = "before\n  - [ ] ".len();
    let (out, caret) = applied_task_enter(src, at..at).unwrap();
    assert_eq!(out, "before\n\nafter");
    assert_eq!(caret, "before\n".len());
    let src = "- [ ] \r\nnext";
    let (out, caret) = applied_task_enter(src, 6..6).unwrap();
    assert_eq!(out, "\r\nnext");
    assert_eq!(caret, 0);
}

#[test]
fn enter_on_a_task_handles_crlf_without_duplicating_the_line_break() {
    let src = "- [x] ok\r\nnext";
    let at = "- [x] ok".len();
    let (out, caret) = applied_task_enter(src, at..at).unwrap();
    assert_eq!(out, "- [x] ok\n- [ ] \r\nnext");
    assert_eq!(caret, "- [x] ok\n- [ ] ".len());
}

#[test]
fn enter_on_non_tasks_fences_markers_and_cross_line_selections_is_ignored() {
    for (src, sel) in [
        ("- item", 6..6),
        ("- [ ]text", 8..8),
        ("-[ ] text", 9..9),
        ("1. [ ] text", 11..11),
        ("- [?] text", 10..10),
        ("plain", 5..5),
        ("```\n- [ ] code\n```", 14..14),
        ("~~~\n- [x] code\n~~~", 14..14),
        ("- [ ] foo", 2..2),
        ("- [ ] foo", 0..5),
        ("- [ ] a\n- [ ] b", 6..10),
    ] {
        assert_eq!(
            applied_task_enter(src, sel.clone()),
            None,
            "{src:?} at {sel:?}"
        );
    }
}

#[test]
fn task_checkboxes_render_larger_on_inactive_lines_only() {
    let src = "- [ ] open\n- [x] done\n- [~] active";
    let inactive = preview(src);
    let muted = rgb(C.text_muted).alpha(0.55);
    assert_ne!(muted, rgb(C.accent));
    for (marker, replacement, color) in [
        ("- [ ] ", "☐ ", muted),
        ("- [x] ", "☑ ", rgb(C.accent)),
        ("- [~] ", "☐ ", muted),
    ] {
        let sp = span(src, &inactive.spans, marker);
        assert_eq!(sp.size, Some(20.0), "{marker:?}");
        assert_eq!(sp.color, Some(color), "{marker:?}");
        assert!(
            inactive
                .replacements
                .iter()
                .any(|(r, s)| &src[r.clone()] == marker && s == replacement),
            "{marker:?} must keep replacing with {replacement:?}"
        );
    }
    let active = compute_live_decorations(src, 0..=0, &C);
    let sp = span(src, &active.spans, "- [ ] ");
    assert_eq!(sp.size, None);
    assert_eq!(sp.color, Some(rgb(C.list_marker)));
    assert!(active.replacements.iter().all(|(r, _)| r.start >= 11));
}

#[test]
fn links_are_clickable_only_in_parsed_link_ranges() {
    let s = "🚀 [猫](https://example.org) `[inline](x)`\n```\n[fenced](y)\n```";
    let range = s.find('[').unwrap()..s.find(')').unwrap() + 1;
    for byte in 0..=s.len() {
        assert_eq!(
            link_at_byte(s, byte).as_deref(),
            range.contains(&byte).then_some("https://example.org")
        );
    }
}

#[test]
fn heading_sizes_and_reveal() {
    for (i, size) in [26., 21., 18., 16., 15., 15.].into_iter().enumerate() {
        let s = format!("{} ação 🚀\r\n", "#".repeat(i + 1));
        let d = preview(&s);
        assert_eq!(d.conceal.len(), 1);
        assert_eq!(d.conceal[0], 0..i + 2);
        let h = span(&s, &d.spans, "ação 🚀");
        assert_eq!(
            (h.size, h.weight, h.color),
            (Some(size), Some(700.), Some(rgb(C.heading)))
        );
        let active = compute_live_decorations(&s, 0..=0, &C);
        assert!(active.conceal.is_empty());
        assert_eq!(
            span(&s, &active.spans, &s[..i + 2]).color,
            Some(rgb(C.text_muted))
        );
    }
}

#[test]
fn inline_styles_and_source_delimiters() {
    let s = "**a** __b__ *c* _d_ ~~ç~~ ``e`f`` [🚀](url)";
    let d = preview(s);
    assert_eq!(
        d.conceal.iter().map(|r| &s[r.clone()]).collect::<Vec<_>>(),
        [
            "**", "**", "__", "__", "*", "*", "_", "_", "~~", "~~", "``", "``", "[", "](url)"
        ]
    );
    for word in ["a", "b"] {
        assert_eq!(span(s, &d.spans, word).weight, Some(700.));
    }
    for word in ["c", "d"] {
        assert!(span(s, &d.spans, word).italic);
    }
    let at = s.find('ç').unwrap();
    assert_eq!(d.strikes, [(at, at + 2, Some(rgb(C.strike)))]);
    let code = span(s, &d.spans, "e`f");
    assert!(code.mono);
    assert_eq!((code.bg, code.bg_pad), (Some(rgb(C.code_bg)), 3.));
    assert_eq!(span(s, &d.spans, "🚀").underline, Some(rgb(C.accent)));
    let active = compute_live_decorations(s, 0..=0, &C);
    assert!(active.conceal.is_empty());
    for r in d.conceal {
        assert_eq!(span(s, &active.spans, &s[r]).color, Some(rgb(C.text_muted)));
    }
}

#[test]
fn block_markers_preserve_indentation_and_reveal() {
    let muted = rgb(C.text_muted).alpha(0.55);
    for (marker, replacement, color) in [
        ("- ", "• ", rgb(C.list_marker)),
        ("* ", "• ", rgb(C.list_marker)),
        ("+ ", "• ", rgb(C.list_marker)),
        ("- [ ] ", "☐ ", muted),
        ("- [x] ", "☑ ", rgb(C.accent)),
        ("- [X] ", "☑ ", rgb(C.accent)),
        ("- [~] ", "☐ ", muted),
        ("> ", "│ ", rgb(C.quote_rule)),
    ] {
        let s = format!("  {marker}Olá");
        let d = preview(&s);
        assert_eq!(d.replacements, [(2..2 + marker.len(), replacement.into())]);
        assert_eq!(span(&s, &d.spans, marker).color, Some(color));
        let active = compute_live_decorations(&s, 0..=0, &C);
        assert!(active.replacements.is_empty());
        assert_eq!(
            span(&s, &active.spans, marker).color,
            Some(rgb(if marker == "> " {
                C.quote_rule
            } else {
                C.list_marker
            }))
        );
    }
    let s = "12. example";
    assert_eq!(
        span(s, &preview(s).spans, "12. ").color,
        Some(rgb(C.list_marker))
    );
    for rule in ["---", "***", "___"] {
        assert_eq!(
            preview(rule).replacements,
            [(0..3, "────────────────".into())]
        );
        assert_eq!(
            span(rule, &compute_live_decorations(rule, 0..=0, &C).spans, rule).color,
            Some(rgb(C.border_strong))
        );
    }
}

#[test]
fn fences_keep_literal_markdown_and_fill_blank_lines() {
    for fence in ["```", "~~~"] {
        let s = format!("{fence}rs\r\n\r\n- **🚀**\r\n{fence}");
        let d = preview(&s);
        assert_eq!(d.line_fills, [LineFill::new(0, s.len()).bg(rgb(C.code_bg))]);
        assert!(d.conceal.is_empty() && d.replacements.is_empty());
        assert_eq!(span(&s, &d.spans, fence).color, Some(rgb(C.text_muted)));
        let body = span(&s, &d.spans, "- **🚀**");
        assert!(body.mono);
        assert_eq!(body.color, Some(rgb(C.code_fg)));
    }
}

#[test]
fn selection_reveals_only_selected_lines() {
    let s = "> **a**\r\n> **b**\r\n> **c**\r\n> **d**";
    let d = compute_live_decorations(s, 1..=2, &C);
    assert_eq!(
        d.line_fills,
        [LineFill::new(0, s.len()).bg(rgb(C.quote_rule).alpha(0.08))]
    );
    assert_eq!(d.replacements, [(0..2, "│ ".into()), (27..29, "│ ".into())]);
    assert_eq!(d.conceal, [2..4, 5..7, 29..31, 32..34]);
}

#[test]
fn partial_documents_have_valid_disjoint_ranges() {
    let source =
        "\r\n> - [X] ***ação🚀***\r\n> ~~é~~ [ç](https://é)\n\n**ab\n🚀**\n\n---\n\n~~~rs\n🦀";
    assert_eq!(
        preview("***x***")
            .conceal
            .iter()
            .map(Range::len)
            .sum::<usize>(),
        6
    );
    for (end, _) in source.char_indices().chain([(source.len(), ' ')]) {
        let s = &source[..end];
        let d = compute_live_decorations(s, 2..=3, &C);
        let valid =
            |r: Range<usize>| assert!(!r.is_empty() && s.get(r.clone()).is_some(), "{s:?}: {r:?}");
        for p in d.spans {
            valid(p.start as usize..p.end as usize);
        }
        for (a, b, _) in d.strikes {
            valid(a..b);
        }
        let mut ranges = d.conceal;
        ranges.extend(d.replacements.into_iter().map(|v| v.0));
        ranges.sort_by_key(|r| r.start);
        let mut prev = 0;
        for r in ranges {
            valid(r.clone());
            assert!(prev <= r.start);
            prev = r.end;
            for byte in r {
                assert!(
                    !(2..=3)
                        .contains(&s.as_bytes()[..byte].iter().filter(|&&b| b == b'\n').count())
                );
            }
        }
    }
}

#[test]
fn raw_highlights_source_without_scaling_headings() {
    let s = "# Title\n\n> - **strong** _em_ `code` [link](url)\n\n```\nbody\n```";
    let spans = compute_raw_spans(s, &C);
    assert!(spans.iter().all(|p| p.size.is_none()));
    for (word, color) in [
        ("Title", C.heading),
        ("> ", C.quote_rule),
        ("- ", C.list_marker),
        ("strong", C.text_strong),
        ("em", C.italic_accent),
        ("code", C.code_fg),
        ("link", C.accent),
        ("](url)", C.text_muted),
        ("body", C.code_fg),
    ] {
        assert_eq!(span(s, &spans, word).color, Some(rgb(color)));
    }
}

#[test]
fn link_display_mapping_matches_the_text_edit_display_map() {
    let sources = [
        "# Heading\r\n\r\n**bold** and *italic* and ~~strike~~",
        "- [ ] task\r\n- [x] done\r\n\r\n> quote\r\n\r\n`code` [link](https://example.com/a)",
        "ação 🚀 **çã** [猫](x)\r\n\r\n```\r\n[a](fenced)\r\n- [ ] no\r\n```",
        "---\r\n\r\n> - [X] ***ação🚀***\r\n> ~~é~~ [ç](https://é)\r\n\r\n![alt](attachments/pic.png)",
    ];
    for source in sources {
        for active in [0..=0, 1..=2, usize::MAX..=usize::MAX] {
            let live = compute_live_decorations(source, active, &C);
            let mut edit = rune::TextEdit::new(source.to_owned());
            edit.set_concealed(live.conceal.clone());
            edit.set_replacements(live.replacements.clone());
            let dmap = edit.display_map_cow();
            let pairs: Vec<(usize, usize)> = (0..=source.len())
                .flat_map(|start| (start..=source.len()).map(move |end| (start, end)))
                .collect();
            let expected = |start: usize, end: usize| {
                let start = dmap.model_to_display(start);
                let end = dmap.model_to_display_end(end);
                (start < end).then_some((start as u32, end as u32))
            };
            let mut links: Vec<rune::Link> = pairs
                .iter()
                .map(|&(start, end)| rune::Link::new(start..end, format!("{start}:{end}")))
                .collect();
            map_links_to_display(&mut links, &live.conceal, &live.replacements, source.len());
            for link in &links {
                let (start, end) = link.id.split_once(':').unwrap();
                let (start, end) = (start.parse().unwrap(), end.parse().unwrap());
                assert_eq!(
                    (link.start, link.end),
                    expected(start, end).unwrap_or_else(|| panic!(
                        "{source:?}: {start}..{end} collapsed but was kept"
                    )),
                    "{source:?} {start}..{end}"
                );
            }
            let surviving = pairs
                .iter()
                .filter(|&&(start, end)| expected(start, end).is_some())
                .count();
            assert_eq!(links.len(), surviving, "{source:?}");
        }
    }
}
