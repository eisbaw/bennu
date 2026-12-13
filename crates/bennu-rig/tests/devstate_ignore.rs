//! `acceptance/devstate.ignore` (TASK-0047): every entry names one field,
//! and a real fixture pair under `acceptance/devstate/` shows that field
//! differs without its entry and nothing differs with the whole list. A
//! planted field that is not on the list still fails.

use std::fs;
use std::path::PathBuf;

use bennu_rig::oracle::{self, IgnoreEntry};

fn acceptance() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../acceptance")
}

fn ignore_list() -> Vec<IgnoreEntry> {
    let text = fs::read_to_string(acceptance().join("devstate.ignore")).unwrap();
    oracle::parse_ignore_list(&text).unwrap()
}

/// Every fixture pair: `(name, primary, standby)` JSON.
fn fixtures() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for e in fs::read_dir(acceptance().join("devstate")).unwrap() {
        let d = e.unwrap().path();
        let read = |f: &str| fs::read_to_string(d.join(f)).unwrap();
        let name = d.file_name().unwrap().to_string_lossy().into_owned();
        out.push((name, read("primary.json"), read("standby.json")));
    }
    out.sort();
    out
}

fn paths(d: &[oracle::FieldDiff]) -> Vec<&str> {
    d.iter().map(|f| f.path.as_str()).collect()
}

#[test]
fn each_entry_has_a_fixture_where_it_alone_differs_without_it() {
    let list = ignore_list();
    assert!(!list.is_empty());
    let fx = fixtures();
    for (i, entry) in list.iter().enumerate() {
        let mut without = list.clone();
        without.remove(i);
        let shown = fx.iter().find(|(_, a, b)| {
            let d = oracle::differing_modulo(a, b, &without).unwrap();
            paths(&d) == [entry.path.as_str()]
        });
        assert!(
            shown.is_some(),
            "no fixture under acceptance/devstate/ shows '{}' differing without its entry",
            entry.path
        );
    }
}

#[test]
fn unplanted_fixtures_are_equal_modulo_the_list() {
    let list = ignore_list();
    for (name, a, b) in fixtures().iter().filter(|f| !f.0.ends_with("-planted")) {
        let d = oracle::differing_modulo(a, b, &list).unwrap();
        assert!(d.is_empty(), "{name}: {}", oracle::render_dev(&d));
    }
}

/// A field not on the list fails even with the whole list (the e2e plant
/// `poc-c-dev-field`, captured).
#[test]
fn a_planted_field_off_the_list_still_differs() {
    let list = ignore_list();
    let (_, a, b) = fixtures()
        .into_iter()
        .find(|f| f.0 == "serial-planted")
        .expect("acceptance/devstate/serial-planted");
    let d = oracle::differing_modulo(&a, &b, &list).unwrap();
    assert_eq!(paths(&d), ["serial (22)/state/scr"]);
}

/// A masked entry ignores its bits only: FS's present bit differing,
/// beside the ignored accessed bit, still fails.
#[test]
fn a_masked_entry_still_fails_on_any_other_bit() {
    let list = ignore_list();
    let (_, a, b) = fixtures()
        .into_iter()
        .find(|f| f.0 == "cpu-segs-planted")
        .expect("acceptance/devstate/cpu-segs-planted");
    let d = oracle::differing_modulo(&a, &b, &list).unwrap();
    assert_eq!(paths(&d), ["cpu (4)/env.segs[4]/flags"]);
}
