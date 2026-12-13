use crate::domain::{Rgb, ThemeDefinition};

fn scalar(input: &str) -> Result<&str, String> {
    let value = input.trim();
    if let Some(quote @ ('\'' | '"')) = value.chars().next() {
        let (body, tail) = value[1..].split_once(quote).ok_or("unterminated quote")?;
        if !tail.trim().is_empty() && !tail.trim_start().starts_with('#') {
            return Err("unexpected text after quoted value".into());
        }
        return Ok(body);
    }
    for (i, _) in value.match_indices('#') {
        if value[..i].ends_with(char::is_whitespace) {
            return Ok(value[..i].trim_end());
        }
    }
    Ok(value)
}

fn color(value: &str) -> Result<Rgb, String> {
    let value = scalar(value)?;
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("expected six hexadecimal digits".into());
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16)
        .map_err(|e| e.to_string())?
        .to_be_bytes();
    Ok([r, g, b])
}

pub fn parse_base16_yaml(id: &str, yaml: &str) -> Result<ThemeDefinition, String> {
    let mut theme = ThemeDefinition {
        id: id.into(),
        name: id.into(),
        author: String::new(),
        palette: [[0; 3]; 16],
    };
    let mut seen = [false; 16];
    let mut in_palette = false;
    for (n, line) in yaml.trim_start_matches('\u{feff}').lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || matches!(trimmed, "---" | "...") {
            continue;
        }
        let nested = line.starts_with(char::is_whitespace);
        if !nested {
            in_palette = false;
        }
        if nested && !in_palette {
            continue;
        }
        let (key, value) = trimmed
            .split_once(':')
            .ok_or_else(|| format!("line {}: expected key: value", n + 1))?;
        let key = key.trim();
        match key {
            "palette" if !nested => {
                in_palette = true;
            }
            "system" if !nested => {
                if !scalar(value)?.eq_ignore_ascii_case("base16") {
                    return Err("expected system: base16".into());
                }
            }
            "scheme" | "name" if !nested => theme.name = scalar(value)?.into(),
            "author" if !nested => theme.author = scalar(value)?.into(),
            _ if key.starts_with("base0") && key.len() == 6 => {
                let index = usize::from_str_radix(&key[5..], 16)
                    .map_err(|_| format!("invalid slot {key}"))?;
                if seen[index] {
                    return Err(format!("duplicate {key}"));
                }
                theme.palette[index] = color(value).map_err(|e| format!("{key}: {e}"))?;
                seen[index] = true;
            }
            _ => (),
        }
    }
    if let Some(i) = seen.iter().position(|v| !v) {
        return Err(format!("missing base0{i:X}"));
    }
    Ok(theme)
}
