pub fn normalize_inline_latex(input: &str) -> String {
    let mut s = input.to_string();
    for (pat, rep) in [
        ("$\\rightarrow$", "→"),
        ("\\rightarrow", "→"),
        ("$\\leftarrow$", "←"),
        ("\\leftarrow", "←"),
        ("$\\Rightarrow$", "⇒"),
        ("\\Rightarrow", "⇒"),
        ("$\\leftrightarrow$", "↔"),
        ("\\leftrightarrow", "↔"),
        ("$\\leq$", "≤"),
        ("\\leq", "≤"),
        ("$\\le$", "≤"),
        ("\\le", "≤"),
        ("$\\geq$", "≥"),
        ("\\geq", "≥"),
        ("$\\ge$", "≥"),
        ("\\ge", "≥"),
        ("$\\neq$", "≠"),
        ("\\neq", "≠"),
        ("$\\times$", "×"),
        ("\\times", "×"),
        ("$\\approx$", "≈"),
        ("\\approx", "≈"),
        ("$\\pm$", "±"),
        ("\\pm", "±"),
    ] {
        if s.contains(pat) {
            s = s.replace(pat, rep);
        }
    }
    s
}

fn skip_math_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn read_math_braced_group(s: &str, start: usize) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    let brace_pos = skip_math_ws(bytes, start);
    if bytes.get(brace_pos) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = brace_pos;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == b'{' {
            depth += 1;
        } else if bytes[i] == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some((s[brace_pos + 1..i].to_string(), i + 1));
            }
        }
        i += 1;
    }
    None
}

fn read_math_atom(s: &str, start: usize) -> Option<(String, usize)> {
    if let Some(group) = read_math_braced_group(s, start) {
        return Some(group);
    }
    let pos = skip_math_ws(s.as_bytes(), start);
    let ch = s.get(pos..)?.chars().next()?;
    if ch == '\\' {
        let mut end = pos + 1;
        let bytes = s.as_bytes();
        while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
            end += 1;
        }
        if end == pos + 1 && end < bytes.len() {
            end += s[end..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        }
        return Some((s[pos..end].to_string(), end));
    }
    Some((ch.to_string(), pos + ch.len_utf8()))
}

fn wrap_compound_frac_part(part: &str) -> String {
    let t = part.trim();
    if t.is_empty() {
        return String::new();
    }
    let already_grouped = t.starts_with('(') && t.ends_with(')');
    if !already_grouped && (t.contains(' ') || t.contains('+') || t.contains('-') || t.contains('/'))
    {
        format!("({t})")
    } else {
        t.to_string()
    }
}

fn to_unicode_superscript_char(c: char) -> Option<char> {
    match c {
        '0' => Some('⁰'),
        '1' => Some('¹'),
        '2' => Some('²'),
        '3' => Some('³'),
        '4' => Some('⁴'),
        '5' => Some('⁵'),
        '6' => Some('⁶'),
        '7' => Some('⁷'),
        '8' => Some('⁸'),
        '9' => Some('⁹'),
        '+' => Some('⁺'),
        '-' => Some('⁻'),
        '=' => Some('⁼'),
        '(' => Some('⁽'),
        ')' => Some('⁾'),
        'n' => Some('ⁿ'),
        'i' => Some('ⁱ'),
        _ => None,
    }
}

fn to_unicode_subscript_char(c: char) -> Option<char> {
    match c {
        '0' => Some('₀'),
        '1' => Some('₁'),
        '2' => Some('₂'),
        '3' => Some('₃'),
        '4' => Some('₄'),
        '5' => Some('₅'),
        '6' => Some('₆'),
        '7' => Some('₇'),
        '8' => Some('₈'),
        '9' => Some('₉'),
        '+' => Some('₊'),
        '-' => Some('₋'),
        '=' => Some('₌'),
        '(' => Some('₍'),
        ')' => Some('₎'),
        'a' => Some('ₐ'),
        'e' => Some('ₑ'),
        'h' => Some('ₕ'),
        'i' => Some('ᵢ'),
        'j' => Some('ⱼ'),
        'k' => Some('ₖ'),
        'l' => Some('ₗ'),
        'm' => Some('ₘ'),
        'n' => Some('ₙ'),
        'o' => Some('ₒ'),
        'p' => Some('ₚ'),
        'r' => Some('ᵣ'),
        's' => Some('ₛ'),
        't' => Some('ₜ'),
        'u' => Some('ᵤ'),
        'v' => Some('ᵥ'),
        'x' => Some('ₓ'),
        _ => None,
    }
}

fn math_command_symbol(cmd: &str) -> Option<&'static str> {
    match cmd {
        // Logic, sets & quantifiers
        "forall" => Some("∀"),
        "exists" => Some("∃"),
        "nexists" => Some("∄"),
        "in" => Some("∈"),
        "notin" => Some("∉"),
        "ni" => Some("∋"),
        "subseteq" => Some("⊆"),
        "subset" => Some("⊂"),
        "supseteq" => Some("⊇"),
        "supset" => Some("⊃"),
        "cup" => Some("∪"),
        "cap" => Some("∩"),
        "setminus" => Some("∖"),
        "emptyset" | "varnothing" => Some("∅"),
        "land" | "wedge" => Some("∧"),
        "lor" | "vee" => Some("∨"),
        "lnot" | "neg" => Some("¬"),
        "vdash" => Some("⊢"),
        "models" => Some("⊨"),
        "top" => Some("⊤"),
        "bot" => Some("⊥"),
        // Big operators & calculus
        "sum" => Some("∑"),
        "prod" => Some("∏"),
        "coprod" => Some("∐"),
        "int" => Some("∫"),
        "oint" => Some("∮"),
        "infty" => Some("∞"),
        "partial" => Some("∂"),
        "nabla" => Some("∇"),
        // Binary operators & relations
        "cdot" => Some("·"),
        "times" => Some("×"),
        "div" => Some("÷"),
        "pm" => Some("±"),
        "mp" => Some("∓"),
        "circ" => Some("∘"),
        "bullet" => Some("•"),
        "oplus" => Some("⊕"),
        "otimes" => Some("⊗"),
        "leq" | "le" => Some("≤"),
        "geq" | "ge" => Some("≥"),
        "neq" | "ne" => Some("≠"),
        "approx" => Some("≈"),
        "equiv" => Some("≡"),
        "sim" => Some("∼"),
        "simeq" => Some("≃"),
        "cong" => Some("≅"),
        "propto" => Some("∝"),
        // Arrows
        "Rightarrow" | "implies" => Some("⇒"),
        "Leftarrow" => Some("⇐"),
        "Leftrightarrow" | "iff" => Some("⇔"),
        "leftrightarrow" => Some("↔"),
        "rightarrow" | "to" => Some("→"),
        "leftarrow" | "gets" => Some("←"),
        "mapsto" => Some("↦"),
        // Delimiters, ellipses & spacing
        "cdots" | "ldots" | "dots" => Some("…"),
        "vdots" => Some("⋮"),
        "ddots" => Some("⋱"),
        "langle" => Some("⟨"),
        "rangle" => Some("⟩"),
        "lfloor" => Some("⌊"),
        "rfloor" => Some("⌋"),
        "lceil" => Some("⌈"),
        "rceil" => Some("⌉"),
        "quad" | "qquad" => Some(" "),
        "left" | "right" => Some(""),
        // Greek letters
        "alpha" => Some("α"),
        "beta" => Some("β"),
        "gamma" => Some("γ"),
        "delta" => Some("δ"),
        "varepsilon" | "epsilon" => Some("ε"),
        "zeta" => Some("ζ"),
        "eta" => Some("η"),
        "theta" => Some("θ"),
        "vartheta" => Some("ϑ"),
        "iota" => Some("ι"),
        "kappa" => Some("κ"),
        "lambda" => Some("λ"),
        "mu" => Some("μ"),
        "nu" => Some("ν"),
        "xi" => Some("ξ"),
        "pi" => Some("π"),
        "rho" => Some("ρ"),
        "sigma" => Some("σ"),
        "tau" => Some("τ"),
        "upsilon" => Some("υ"),
        "varphi" | "phi" => Some("φ"),
        "chi" => Some("χ"),
        "psi" => Some("ψ"),
        "omega" => Some("ω"),
        "Gamma" => Some("Γ"),
        "Delta" => Some("Δ"),
        "Theta" => Some("Θ"),
        "Lambda" => Some("Λ"),
        "Xi" => Some("Ξ"),
        "Pi" => Some("Π"),
        "Sigma" => Some("Σ"),
        "Upsilon" => Some("Υ"),
        "Phi" => Some("Φ"),
        "Psi" => Some("Ψ"),
        "Omega" => Some("Ω"),
        _ => None,
    }
}

fn map_mathbb_text(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    for ch in inner.chars() {
        out.push(match ch {
            'R' => 'ℝ',
            'N' => 'ℕ',
            'Z' => 'ℤ',
            'Q' => 'ℚ',
            'C' => 'ℂ',
            'P' => 'ℙ',
            'F' => '𝔽',
            other => other,
        });
    }
    out
}

const MAX_MATH_DEPTH: usize = 24;

/// Converts LaTeX expressions (commands, fractions, roots, superscripts/subscripts)
/// into readable Unicode typography for inline pills and math cards.
pub fn render_math_unicode(raw: &str) -> String {
    render_math_unicode_inner(raw, 0)
}

fn render_math_unicode_inner(raw: &str, depth: usize) -> String {
    if depth >= MAX_MATH_DEPTH {
        return raw.trim().to_string();
    }
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;

    while i < bytes.len() {
        let rest = &raw[i..];
        let Some(ch) = rest.chars().next() else {
            break;
        };

        if ch == '\\' {
            if i + 1 >= bytes.len() {
                break;
            }
            let next_b = bytes[i + 1];
            match next_b {
                b'\\' => {
                    out.push('\n');
                    i += 2;
                    continue;
                }
                b',' | b';' | b':' | b' ' => {
                    out.push(' ');
                    i += 2;
                    continue;
                }
                b'!' => {
                    i += 2;
                    continue;
                }
                b'{' | b'}' | b'%' | b'$' | b'&' | b'_' | b'#' => {
                    out.push(next_b as char);
                    i += 2;
                    continue;
                }
                _ => {}
            }

            let mut cmd_end = i + 1;
            while cmd_end < bytes.len() && bytes[cmd_end].is_ascii_alphabetic() {
                cmd_end += 1;
            }
            if cmd_end == i + 1 {
                let nc = raw[i + 1..].chars().next().unwrap_or(' ');
                out.push(nc);
                i += 1 + nc.len_utf8();
                continue;
            }

            let cmd = &raw[i + 1..cmd_end];
            let next_idx = cmd_end;
            match cmd {
                "frac" | "dfrac" | "tfrac" => {
                    if let Some((num, after_num)) = read_math_atom(raw, cmd_end) {
                        if let Some((den, after_den)) = read_math_atom(raw, after_num) {
                            let n_conv =
                                wrap_compound_frac_part(&render_math_unicode_inner(&num, depth + 1));
                            let d_conv =
                                wrap_compound_frac_part(&render_math_unicode_inner(&den, depth + 1));
                            out.push_str(&format!("{n_conv}/{d_conv}"));
                            i = after_den;
                            continue;
                        }
                    }
                }
                "sqrt" => {
                    let mut root_prefix = None;
                    let after_ws = skip_math_ws(bytes, cmd_end);
                    let mut arg_start = cmd_end;
                    if bytes.get(after_ws) == Some(&b'[') {
                        if let Some(close_rel) = raw[after_ws + 1..].find(']') {
                            root_prefix = Some(render_math_unicode_inner(
                                &raw[after_ws + 1..after_ws + 1 + close_rel],
                                depth + 1,
                            ));
                            arg_start = after_ws + 1 + close_rel + 1;
                        }
                    }
                    if let Some((inner, after_inner)) = read_math_atom(raw, arg_start) {
                        let inner_conv = render_math_unicode_inner(&inner, depth + 1);
                        if let Some(deg) = root_prefix {
                            let sup_deg: String = deg
                                .chars()
                                .filter_map(to_unicode_superscript_char)
                                .collect();
                            if !sup_deg.is_empty() && sup_deg.chars().count() == deg.chars().count() {
                                out.push_str(&sup_deg);
                            }
                        }
                        if inner_conv.chars().count() <= 1 {
                            out.push_str(&format!("√{inner_conv}"));
                        } else {
                            out.push_str(&format!("√({inner_conv})"));
                        }
                        i = after_inner;
                        continue;
                    }
                }
                "mathbb" => {
                    if let Some((inner, after_inner)) = read_math_atom(raw, cmd_end) {
                        out.push_str(&map_mathbb_text(&inner));
                        i = after_inner;
                        continue;
                    }
                }
                "text" | "textrm" | "operatorname" => {
                    if let Some((inner, after_inner)) = read_math_braced_group(raw, cmd_end) {
                        out.push_str(&inner);
                        i = after_inner;
                        continue;
                    }
                }
                "mathrm" | "mathbf" | "mathit" | "mathcal" | "mathsf" => {
                    if let Some((inner, after_inner)) = read_math_braced_group(raw, cmd_end) {
                        out.push_str(&render_math_unicode_inner(&inner, depth + 1));
                        i = after_inner;
                        continue;
                    }
                }
                "begin" | "end" => {
                    if let Some((_, after_inner)) = read_math_braced_group(raw, cmd_end) {
                        i = after_inner;
                        continue;
                    }
                }
                _ => {
                    if let Some(sym) = math_command_symbol(cmd) {
                        out.push_str(sym);
                        // Consume single space right after delimiter/control word when followed by alphanum?
                        // Preserving spaces avoids fusing adjacent identifiers like `\forall x`.
                        i = cmd_end;
                        continue;
                    }
                }
            }
            // Fallback for unknown commands like \sin, \log, \det
            out.push_str(cmd);
            i = next_idx;
            continue;
        }

        if ch == '^' || ch == '_' {
            let is_sup = ch == '^';
            if let Some((raw_script, after_script)) = read_math_atom(raw, i + 1) {
                let converted = render_math_unicode_inner(&raw_script, depth + 1);
                let trimmed = converted.trim();
                let mapped: String = if is_sup {
                    trimmed
                        .chars()
                        .filter_map(to_unicode_superscript_char)
                        .collect()
                } else {
                    trimmed
                        .chars()
                        .filter_map(to_unicode_subscript_char)
                        .collect()
                };
                if !trimmed.is_empty() && mapped.chars().count() == trimmed.chars().count() {
                    out.push_str(&mapped);
                } else if trimmed.chars().count() <= 1 {
                    out.push(ch);
                    out.push_str(trimmed);
                } else {
                    out.push(ch);
                    out.push('(');
                    out.push_str(trimmed);
                    out.push(')');
                }
                i = after_script;
                continue;
            }
        }

        if ch == '&' {
            out.push(' ');
            i += 1;
            continue;
        }

        out.push(ch);
        i += ch.len_utf8();
    }

    out.lines()
        .map(|line| {
            let mut collapsed = String::with_capacity(line.len());
            let mut prev_space = false;
            for c in line.trim().chars() {
                if c == ' ' {
                    if !prev_space {
                        collapsed.push(' ');
                    }
                    prev_space = true;
                } else {
                    collapsed.push(c);
                    prev_space = false;
                }
            }
            collapsed
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}
