//! TASK-0116: the fenced old primary rejoins as the new primary's standby.
//!
//! Runs after a `pocj-isolate` journey passed: the old primary (node
//! `primary`) was fenced on ack K and still runs, cut off; the standby
//! (node `standby`) was promoted from generation G, a copy of which its
//! receiver kept (`--keep-generation`).
//!
//! The falsifier ([`falsify`]): stop the old QEMU and ask it which pages
//! may differ from what its standby held (`x-bennu-dirty`: dirty since
//! its last cut, plus what that cut carried, in case the standby never
//! committed it). Every page where its RAM file differs from G must be
//! one of them; otherwise a delta rejoin would be unsound and the run
//! fails naming the pages outside. Its control: the dirty bitmap alone
//! (`last-cut: false`) is reported too; it misses pages whenever the old
//! primary's last cut never reached the standby's commit, which shows the
//! check can fail. Writes `rejoin-falsifier`.

use std::path::Path;

use crate::delta::PAGE;
use crate::oracle;
use crate::poc::read_index;
use crate::rig::{Result, Rig, write_new};
use crate::scenarios::{ensure, say};
use crate::topology::PRIMARY;

/// What follows the isolate journey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The falsifier only.
    Falsify,
}

/// The promoted generation the receiver keeps, on the standby's tmpfs.
pub const GENERATION: &str = "generation.ram";

/// The old primary's side, after the journey.
pub struct OldPrimary<'a> {
    /// Its RAM tmpfs and the shared RAM file on it.
    pub ram_dir: &'a Path,
    pub ram_file: &'a Path,
    pub ram_size: u64,
}

/// The falsifier (see the module doc). Leaves the old QEMU stopped;
/// returns the page indices `x-bennu-dirty` named.
pub fn falsify(
    rig: &mut Rig,
    out: &Path,
    old: &OldPrimary,
    generation: &Path,
) -> Result<Vec<u64>> {
    rig.qmp(PRIMARY, r#"{"execute": "stop"}"#)?;
    let mut dirty_set = |name: &str, last_cut: bool| -> Result<(Vec<u64>, String)> {
        let file = old.ram_dir.join(name);
        let reply = rig.qmp(
            PRIMARY,
            &format!(
                r#"{{"execute": "x-bennu-dirty", "arguments": {{"filename": "{}", "last-cut": {last_cut}}}}}"#,
                file.display()
            ),
        )?;
        Ok((read_index(&file)?, reply))
    };
    let (named, reply) = dirty_set("old-dirty", true)?;
    let (bitmap_only, _) = dirty_set("old-dirty-bitmap-only", false)?;
    let n = |k: &str| crate::qmp::field_u64(&reply, k);
    let differ: Vec<u64> = oracle::ram_diff_files(generation, old.ram_file)?
        .iter()
        .map(|d| oracle::offset(d.gpa, old.ram_size) / PAGE as u64)
        .collect();
    let outside = outside(&differ, &named);
    let control = outside_count(&differ, &bitmap_only);
    let text = format!(
        "bennu-rejoin-falsifier 1\ndiffering-pages {}\nnamed-pages {} dirty {} last-cut {}\n\
         control-outside-bitmap-only {control}\noutside {}\n{}",
        differ.len(),
        named.len(),
        n("dirty")?,
        n("last-cut")?,
        outside.len(),
        outside
            .iter()
            .take(20)
            .map(|p| format!("outside-page-offset {:#x}\n", p * PAGE as u64))
            .collect::<String>()
    );
    write_new(&out.join("rejoin-falsifier"), &text)?;
    say(&format!("rejoin falsifier: {}", text.replace('\n', "; ")));
    ensure(outside.is_empty(), || {
        format!(
            "unsound: {} page(s) of the old primary differ from the promoted generation but \
             are not in its dirty set\n{text}",
            outside.len()
        )
    })?;
    // Not vacuous: the old primary wrote after the generation it lost.
    ensure(!differ.is_empty(), || {
        format!("falsifier vacuous: the old primary's RAM equals the generation\n{text}")
    })?;
    Ok(named)
}

/// The pages of `differ` not in `named` (ascending). Pure.
pub fn outside(differ: &[u64], named: &[u64]) -> Vec<u64> {
    differ
        .iter()
        .copied()
        .filter(|p| named.binary_search(p).is_err())
        .collect()
}

fn outside_count(differ: &[u64], named: &[u64]) -> usize {
    outside(differ, named).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_missing_from_the_named_set_is_outside() {
        assert!(outside(&[1, 5, 9], &[1, 5, 9, 12]).is_empty());
        assert_eq!(outside(&[1, 5, 9], &[1, 9]), [5]);
        assert_eq!(outside(&[3], &[]), [3]);
    }
}
