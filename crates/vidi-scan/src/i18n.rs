//! Network-face chrome (vidi-scan).
//!
//! One canonical English page template per face (`page.html`,
//! `blocks-page.html`) plus the `i18n.json` dictionary. The site is
//! English-only: the per-language page trees and the language switcher are
//! retired, so every visible string is looked up in the single `en` table,
//! and the chrome (top nav, footer columns) is built here so the network
//! face carries the site-wide vocabulary already in service on
//! www.vidichain.com. A missing key fails the render loudly.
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

/// The render languages. The site is English-only: one canonical face per
/// page, no per-language subtrees, no switcher.
pub const LANGS: [&str; 1] = ["en"];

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

/// Fail loudly if the dictionary is incomplete (the strip cycle renders the
/// English face every refresh — a partial dictionary must never publish a
/// half-filled face).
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

/// Look up one string. Missing keys panic: a face must never fall back
/// silently to an empty or placeholder string (that is how broken pages ship).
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

/// The lookup language. The site is English-only; any other request is a
/// caller bug and fails loudly.
fn only_english(lang: &str) {
    if lang != "en" {
        panic!("i18n: unknown language {lang} (the site is English-only)");
    }
}

pub fn html_lang(lang: &str) -> &'static str {
    only_english(lang);
    "en"
}

/// No face carries a dir attribute: English is LTR, the browser default.
pub fn dir_attr(lang: &str) -> &'static str {
    only_english(lang);
    ""
}

/// The marketing-site root (brand link target).
pub fn brand_home(lang: &str) -> String {
    only_english(lang);
    MAIN.to_string()
}

/// The eleven top-nav <a> lines: eight internal pages by their absolute
/// marketing-site URL, then the three subdomain faces.
pub fn nav_items(lang: &str) -> String {
    only_english(lang);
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
        out.push_str(&format!("      <a href=\"{MAIN}{page}\">{}</a>\n", s(lang, key)));
    }
    for (base, key, cur) in [
        ("https://network.vidichain.com/", "nav_network", true),
        ("https://pool-net.vidichain.com/", "nav_pool", false),
        ("https://vidilab.vidichain.com/", "nav_lab", false),
    ] {
        if cur {
            out.push_str(&format!(
                "      <a class=\"on\" href=\"{base}\" aria-current=\"page\">{}</a>\n",
                s(lang, key)
            ));
        } else {
            out.push_str(&format!(
                "      <a href=\"{base}\">{}</a>\n",
                s(lang, key)
            ));
        }
    }
    out
}

/// The four footer columns with their headings and link labels.
pub fn foot_nav(lang: &str) -> String {
    only_english(lang);
    let cols: [(&str, Vec<(String, &str)>); 4] = [
        (
            "foot_learn",
            vec![
                (format!("{MAIN}story.html"), "f_story"),
                (format!("{MAIN}why.html"), "f_why"),
                (format!("{MAIN}whitepaper.html"), "f_white"),
                (format!("{MAIN}verify.html"), "f_verify"),
                (format!("{MAIN}wordcloud.html"), "f_words"),
            ],
        ),
        (
            "foot_use",
            vec![
                (format!("{MAIN}start.html"), "f_start"),
                (format!("{MAIN}token.html"), "f_token"),
                (format!("{MAIN}params.html"), "f_params"),
                (format!("{MAIN}downloads.html"), "f_downloads"),
            ],
        ),
        (
            "foot_network",
            vec![
                ("https://network.vidichain.com/".to_string(), "f_explorer"),
                ("https://network.vidichain.com/conformance.html".to_string(), "f_conf"),
                ("https://pool-net.vidichain.com/".to_string(), "f_pool"),
                (format!("{MAIN}dashboard.html"), "f_stats"),
            ],
        ),
        (
            "foot_launch",
            vec![
                (format!("{MAIN}countdown.html"), "f_launch"),
                ("https://vidilab.vidichain.com/packs/".to_string(), "f_packs"),
                (format!("{MAIN}llms.txt"), "f_llms"),
                ("https://github.com/vidichain".to_string(), "f_github"),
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
                "https://network.vidichain.com/".to_string()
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
    fn the_dictionary_covers_the_english_key_set() {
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
        let nav = nav_items("en");
        assert!(nav.contains("https://www.vidichain.com/story.html"));
        assert!(nav.contains("<a class=\"on\" href=\"https://network.vidichain.com/\""));
        assert!(!nav.contains("www.vidichain.com/en/"));
        assert!(!nav.contains("hreflang"), "no language switcher rides the nav");
        let foot = foot_nav("en");
        assert!(foot.contains("https://network.vidichain.com/"));
        assert!(foot.contains("https://www.vidichain.com/story.html"));
    }

    #[test]
    fn non_english_is_a_loud_caller_bug() {
        let result = std::panic::catch_unwind(|| html_lang("zh"));
        assert!(result.is_err(), "a retired language must fail loudly");
    }
}
