//! The register of access to the user's functions (Task 056, REQ-UX-ACCESS-01) and its guard.
//!
//! `docs/feature-access/register.psv` lists every user function with its sub-points, the route to it from Start and the evidence for it.
//! `docs/feature-access/baseline-ids.txt` is the FROZEN list of ID+Sub entries: a row can only disappear together with its line there, which
//! shows in the Git diff, and a function can only be retired by an explicit owner decision (`wycofano` + a `D-` number). The check below
//! never generates a baseline from the current screen and never accepts one: it only compares the register with the frozen list, with the
//! tests that claim the rows and with the tests the register names.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const REGISTER: &str = include_str!("../../../docs/feature-access/register.psv");
const BASELINE: &str = include_str!("../../../docs/feature-access/baseline-ids.txt");
const TREE_TESTS: &str = include_str!("app/tree_tests.rs");

/// The fates a row may have. `wycofano` is only valid with an owner decision number in the notes.
const FATES: &[&str] = &[
    "zachowano",
    "przeniesiono",
    "przywrócono",
    "dodano",
    "wycofano",
];

#[derive(Debug, Clone)]
struct Row {
    key: String,
    fate: String,
    evidence: String,
    notes: String,
    line: usize,
}

fn rows() -> Vec<Row> {
    REGISTER
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|(i, l)| {
            let f: Vec<&str> = l.split('|').collect();
            assert_eq!(
                f.len(),
                10,
                "register line {} has {} columns, not 10: {l}",
                i + 1,
                f.len()
            );
            Row {
                key: format!("{}{}", f[0], f[1]),
                fate: f[7].to_string(),
                evidence: f[8].to_string(),
                notes: f[9].to_string(),
                line: i + 1,
            }
        })
        .collect()
}

fn baseline() -> BTreeSet<String> {
    BASELINE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| l.trim().to_string())
        .collect()
}

/// Every `"X-00a"` literal of the view-tree tests: the rows those tests claim.
fn claimed_in_tree_tests() -> BTreeSet<String> {
    let b = TREE_TESTS.as_bytes();
    let mut out = BTreeSet::new();
    let mut i = 0;
    while i + 7 <= b.len() {
        if b[i] == b'"'
            && b[i + 1].is_ascii_uppercase()
            && b[i + 2] == b'-'
            && b[i + 3].is_ascii_digit()
            && b[i + 4].is_ascii_digit()
            && b[i + 5].is_ascii_lowercase()
            && b[i + 6] == b'"'
        {
            out.insert(String::from_utf8_lossy(&b[i + 1..i + 6]).into_owned());
        }
        i += 1;
    }
    out
}

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name()
                .is_some_and(|n| n == "target" || n == "perf-results")
            {
                continue;
            }
            rust_sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn all_test_names() -> BTreeSet<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    rust_sources(&root, &mut files);
    let mut names = BTreeSet::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        for line in text.lines() {
            let l = line.trim_start();
            if let Some(rest) = l.strip_prefix("fn ").or_else(|| l.strip_prefix("pub fn ")) {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    names.insert(name);
                }
            }
        }
    }
    names
}

#[test]
fn the_register_keeps_every_function_of_the_frozen_list_and_every_claim_is_backed() {
    let rows = rows();
    let base = baseline();
    let keys: BTreeMap<String, &Row> = rows.iter().map(|r| (r.key.clone(), r)).collect();
    assert_eq!(
        keys.len(),
        rows.len(),
        "an ID+Sub appears twice in the register"
    );
    // 1. nothing of the frozen list disappeared
    let missing: Vec<&String> = base.iter().filter(|k| !keys.contains_key(*k)).collect();
    assert!(
        missing.is_empty(),
        "functions removed from the register without an owner decision: {missing:?}"
    );
    // 2. the 81 numbered functions are all there
    // the numbered functions of the owner's list (B, O, P, E, X, N, R, U); `Z-` rows are extra functions found in the code
    let mains: BTreeSet<&str> = rows
        .iter()
        .filter(|r| !r.key.starts_with('Z'))
        .map(|r| &r.key[..4])
        .collect();
    assert_eq!(
        mains.len(),
        81,
        "the register must hold the 81 numbered functions: {}",
        mains.len()
    );
    // 3. a new row must be added to the frozen list in the same change (so that its later removal shows up too)
    let unlisted: Vec<&String> = keys.keys().filter(|k| !base.contains(*k)).collect();
    assert!(
        unlisted.is_empty(),
        "rows missing from baseline-ids.txt (add them in the same change): {unlisted:?}"
    );
    // 4. fates and the owner decision behind a retirement
    for r in &rows {
        assert!(
            FATES.contains(&r.fate.as_str()),
            "line {}: unknown fate '{}'",
            r.line,
            r.fate
        );
        if r.fate == "wycofano" {
            assert!(
                r.notes.contains("D-"),
                "line {}: a retired function needs the owner decision number in the notes",
                r.line
            );
        }
    }
    // 5. the evidence is real: a view-tree test claims the row, a named test exists, "none" says NOT RUN
    let claimed = claimed_in_tree_tests();
    let tests = all_test_names();
    let mut problems = Vec::new();
    for r in &rows {
        match r.evidence.split_once(':') {
            Some(("tree", name)) => {
                if !tests.contains(name) {
                    problems.push(format!(
                        "line {}: tree test '{name}' does not exist",
                        r.line
                    ));
                }
                if !claimed.contains(&r.key) {
                    problems.push(format!(
                        "line {}: {} names the tree test '{name}' but no test claims it",
                        r.line, r.key
                    ));
                }
            }
            Some(("code", name)) => {
                if !tests.contains(name) {
                    problems.push(format!(
                        "line {}: code test '{name}' does not exist",
                        r.line
                    ));
                }
            }
            None if r.evidence == "none" => {
                if !r.notes.starts_with("NOT RUN") {
                    problems.push(format!(
                        "line {}: a row without a test must say NOT RUN in the notes",
                        r.line
                    ));
                }
            }
            _ => problems.push(format!(
                "line {}: evidence '{}' is neither tree:, code: nor none",
                r.line, r.evidence
            )),
        }
    }
    assert!(
        problems.is_empty(),
        "the register and its evidence disagree:\n{}",
        problems.join("\n")
    );
    // 6. nothing is claimed that the register does not know
    let unknown: Vec<&String> = claimed.iter().filter(|c| !keys.contains_key(*c)).collect();
    assert!(
        unknown.is_empty(),
        "claimed rows missing from the register: {unknown:?}"
    );
}
