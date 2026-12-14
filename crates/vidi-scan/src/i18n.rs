//! Network-face localization (vidi-scan).
//!
//! One canonical English page template per face (`page.html`, `blocks-page.html`)
//! plus the `i18n.json` dictionary: every visible string is looked up per
//! language, and the chrome (top nav, language bar, footer columns) is built
//! here so all twenty-one faces carry the site-wide vocabulary already in
//! service on www.vidichain.com (red line 4). English is the canonical source; every
//! derived language must carry the complete key set or the render fails loudly.
//!
//! Placeholder syntax is `{name}` where `name` is `[A-Za-z0-9_]+`. Substitution
//! is single-pass: inserted values are never re-scanned, so a dictionary value
//! may itself contain produced text. CSS braces (`{ color: red }`) never match
//! the identifier rule and pass through untouched.

// Copyright 2026 The VIDI Project Authors
// SPDX-License-Identifier: Apache-2.0
// Licensed under the Apache License, Version 2.0 — see the LICENSE file
// shipped alongside this crate. You may not use this file except in
// compliance with the License.
use std::collections::HashMap;
use std::sync::OnceLock;

pub const LANGS: [&str; 21] = [
    "en", "ar", "id", "es", "zh", "hr", "de", "el", "he", "fr", "it", "ja",
    "nl", "ko", "pl", "pt", "ru", "ro", "tr", "sk", "sv",
];

/// Language-bar labels and attributes, in service site-wide (the same
/// sequence the marketing site's switcher carries).
const LANGBAR: [(&str, &str, &str); 21] = [
    ("en", "EN", "en"),
    ("ar", "العربية", "ar"),
    ("id", "ID", "id"),
    ("es", "ES", "es"),
    ("zh", "中文", "zh-CN"),
    ("hr", "HR", "hr"),
    ("de", "DE", "de"),
    ("el", "EL", "el"),
    ("he", "עברית", "he"),
    ("fr", "FR", "fr"),
    ("it", "IT", "it"),
    ("ja", "日本語", "ja"),
    ("nl", "NL", "nl"),
    ("ko", "한국어", "ko"),
    ("pl", "PL", "pl"),
    ("pt", "PT", "pt-BR"),
    ("ru", "RU", "ru"),
    ("ro", "RO", "ro"),
    ("tr", "TR", "tr"),
    ("sk", "SK", "sk"),
    ("sv", "SV", "sv"),
];

const MAIN: &str = "https://www.vidichain.com/";

fn table() -> &'static HashMap<String, HashMap<String, String>> {
    static T: OnceLock<HashMap<String, HashMap<String, String>>> = OnceLock::new();
    T.get_or_init(|| {
        let raw: serde_json::Value = serde_json::from_str(include_str!("i18n.json"))
            .expect("i18n.json is not valid JSON");
        let mut out: HashMap<String, HashMap<String, String>> = HashMap::new();
        for (lang, obj) in raw.as_object().expect("i18n.json root is an object") {
            let mut m = HashMap::new();
            for (k, v) in obj.as_object().expect("language value is an object") {
                m.insert(
                    k.clone(),
                    v.as_str()
                        .unwrap_or_else(|| panic!("i18n.json {lang}.{k} is not a string"))
                        .to_string(),
                );
            }
            out.insert(lang.clone(), m);
        }
        out
    })
}

/// Fail loudly if a language is missing keys (the strip cycle renders all
/// twenty-one faces every refresh — a partial dictionary must never publish a
/// half-translated face).
pub fn validate(lang: &str) -> Result<(), String> {
    let t = table();
    let Some(en) = t.get("en") else {
        return Err("i18n.json has no en table".into());
    };
    let Some(m) = t.get(lang) else {
        return Err(format!("i18n.json has no {lang} table"));
    };
    let missing: Vec<&str> = en
        .keys()
        .filter(|k| !m.contains_key(*k))
        .map(|s| s.as_str())
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("i18n {lang} missing keys: {missing:?}"))
    }
}

/// Look up one string. Missing keys panic: a translated face must never fall
/// back silently to English (that is how half-translated pages ship).
pub fn s(lang: &str, key: &str) -> String {
    table()
        .get(lang)
        .and_then(|m| m.get(key))
        .cloned()
        .unwrap_or_else(|| panic!("i18n: no key {key} for language {lang}"))
}

/// Single-pass `{name}` substitution. Values already produced elsewhere are
/// inserted verbatim and never re-scanned.
pub fn fill(tpl: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(tpl.len() + 256);
    let bytes = tpl.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(j) = tpl[i + 1..].find('}') {
                let name = &tpl[i + 1..i + 1 + j];
                if !name.is_empty()
                    && name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                {
                    if let Some((_, v)) = vars.iter().find(|(k, _)| *k == name) {
                        out.push_str(v);
                        i = i + 1 + j + 1;
                        continue;
                    }
                }
            }
        }
        let ch = tpl[i..].chars().next().expect("valid char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// `fill` for one dictionary key with its placeholders.
pub fn tf(lang: &str, key: &str, vars: &[(&str, &str)]) -> String {
    fill(&s(lang, key), vars)
}

fn lang_prefix(lang: &str) -> &'static str {
    match lang {
        "en" => "",
        "ar" => "ar/",
        "id" => "id/",
        "es" => "es/",
        "zh" => "zh/",
        "hr" => "hr/",
        "de" => "de/",
        "el" => "el/",
        "he" => "he/",
        "fr" => "fr/",
        "it" => "it/",
        "ja" => "ja/",
        "nl" => "nl/",
        "ko" => "ko/",
        "pl" => "pl/",
        "pt" => "pt/",
        "ru" => "ru/",
        "ro" => "ro/",
        "tr" => "tr/",
        "sk" => "sk/",
        "sv" => "sv/",
        _ => panic!("i18n: unknown language {lang}"),
    }
}

pub fn html_lang(lang: &str) -> &'static str {
    match lang {
        "zh" => "zh-CN",
        other => {
            for (code, _, tag) in LANGBAR {
                if code == other {
                    return tag;
                }
            }
            panic!("i18n: unknown language {lang}")
        }
    }
}

/// Right-to-left languages carry `dir="rtl"` on <html>; every other face
/// renders without a dir attribute (the browser default is LTR).
pub fn dir_attr(lang: &str) -> &'static str {
    match lang {
        "ar" | "he" => " dir=\"rtl\"",
        _ => "",
    }
}

/// The marketing-site root for this language (brand link target).
pub fn brand_home(lang: &str) -> String {
    format!("{MAIN}{}", lang_prefix(lang))
}

/// The eleven top-nav <a> lines: eight internal pages by their absolute
/// marketing-site URL in this language, then the three subdomain faces.
pub fn nav_items(lang: &str) -> String {
    let internal = [
        ("", "nav_home"),
        ("story.html", "nav_story"),
        ("why.html", "nav_why"),
        ("verify.html", "nav_verify"),
        ("params.html", "nav_params"),
        ("token.html", "nav_token"),
        ("whitepaper.html", "nav_paper"),
        ("wordcloud.html", "nav_words"),
    ];
    let mut out = String::new();
    for (page, key) in internal {
        out.push_str(&format!(
            "      <a href=\"{MAIN}{}{page}\">{}</a>\n",
            lang_prefix(lang),
            s(lang, key)
        ));
    }
    for (base, key, cur) in [
        ("https://network.vidichain.com/", "nav_network", true),
        ("https://pool-net.vidichain.com/", "nav_pool", false),
        ("https://vidilab.vidichain.com/", "nav_lab", false),
    ] {
        let href = if key == "nav_network" {
            format!("{base}{}", lang_prefix(lang))
        } else {
            base.to_string()
        };
        if cur {
            out.push_str(&format!(
                "      <a class=\"on\" href=\"{href}\" aria-current=\"page\">{}</a>\n",
                s(lang, key)
            ));
        } else {
            out.push_str(&format!(
                "      <a href=\"{href}\">{}</a>\n",
                s(lang, key)
            ));
        }
    }
    out
}

/// Language bar: twenty-one links inside the network site itself (this is
/// the fix — the switcher used to point at the marketing site's language
/// roots). `page` is "index" or "blocks".
pub fn langbar(lang: &str, page: &str) -> String {
    let mut out = String::new();
    for (code, label, tag) in LANGBAR {
        let href = match (code, page) {
            ("en", "index") => "https://network.vidichain.com/".to_string(),
            ("en", "blocks") => "https://network.vidichain.com/blocks.html".to_string(),
            (l, "index") => format!("https://network.vidichain.com/{l}/"),
            (l, "blocks") => format!("https://network.vidichain.com/{l}/blocks.html"),
            _ => unreachable!(),
        };
        if code == lang {
            out.push_str(&format!(
                "        <a class=\"on\" href=\"{href}\" hreflang=\"{}\" lang=\"{tag}\" aria-current=\"true\">{label}</a>\n",
                if code == "zh" { "zh-CN" } else { code }
            ));
        } else {
            out.push_str(&format!(
                "        <a href=\"{href}\" hreflang=\"{}\" lang=\"{tag}\">{label}</a>\n",
                if code == "zh" { "zh-CN" } else { code }
            ));
        }
    }
    out
}

/// The four footer columns with translated headings and link labels.
pub fn foot_nav(lang: &str) -> String {
    let p = lang_prefix(lang);
    let cols: [(&str, Vec<(String, &str)>); 4] = [
        (
            "foot_learn",
            vec![
                (format!("{MAIN}{p}story.html"), "f_story"),
                (format!("{MAIN}{p}why.html"), "f_why"),
                (format!("{MAIN}{p}whitepaper.html"), "f_white"),
                (format!("{MAIN}{p}verify.html"), "f_verify"),
                (format!("{MAIN}{p}wordcloud.html"), "f_words"),
            ],
        ),
        (
            "foot_use",
            vec![
                (format!("{MAIN}{p}start.html"), "f_start"),
                (format!("{MAIN}{p}token.html"), "f_token"),
                (format!("{MAIN}{p}params.html"), "f_params"),
                (format!("{MAIN}{p}downloads.html"), "f_downloads"),
            ],
        ),
        (
            "foot_network",
            vec![
                ("https://network.vidichain.com/".to_string(), "f_explorer"),
                ("https://network.vidichain.com/conformance.html".to_string(), "f_conf"),
                ("https://pool-net.vidichain.com/".to_string(), "f_pool"),
                (format!("{MAIN}{p}dashboard.html"), "f_stats"),
            ],
        ),
        (
            "foot_launch",
            vec![
                (format!("{MAIN}{p}countdown.html"), "f_launch"),
                ("https://vidilab.vidichain.com/packs/".to_string(), "f_packs"),
                (format!("{MAIN}llms.txt"), "f_llms"),
                ("https://github.com/vidichain/vidi".to_string(), "f_github"),
                ("https://discord.gg/9efzxwZrj".to_string(), "f_discord"),
                ("https://x.com/vidichain".to_string(), "f_x"),
            ],
        ),
    ];
    let mut out = String::new();
    for (heading, links) in cols {
        out.push_str(&format!(
            "      <div class=\"foot-col\"><p class=\"foot-h\">{}</p>",
            s(lang, heading)
        ));
        for (href, key) in links {
            let href = if key == "f_explorer" {
                format!("https://network.vidichain.com/{p}")
            } else {
                href
            };
            let label = if key == "f_llms" {
                "llms.txt".to_string()
            } else if key == "f_github" {
                "GitHub".to_string()
            } else if key == "f_discord" {
                "Discord".to_string()
            } else if key == "f_x" {
                "X".to_string()
            } else {
                s(lang, key)
            };
            out.push_str(&format!("<a href=\"{href}\">{label}</a>"));
        }
        out.push_str("</div>\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_covers_the_english_key_set() {
        for lang in LANGS {
            validate(lang).unwrap_or_else(|e| panic!("{e}"));
        }
    }

    #[test]
    fn fill_is_single_pass_and_leaves_css_alone() {
        let got = fill(
            "a {x} b { color: red } {y}",
            &[("x", "{not_rescanned}"), ("y", "Y")],
        );
        assert_eq!(got, "a {not_rescanned} b { color: red } Y");
    }

    #[test]
    fn chrome_links_stay_inside_the_network_site() {
        let lb = langbar("zh", "index");
        assert!(lb.contains("https://network.vidichain.com/zh/"));
        assert!(lb.contains("https://network.vidichain.com/"));
        assert!(!lb.contains("www.vidichain.com/zh/"));
        let nav = nav_items("zh");
        assert!(nav.contains("https://www.vidichain.com/zh/story.html"));
        assert!(nav.contains("https://network.vidichain.com/"));
    }
}
