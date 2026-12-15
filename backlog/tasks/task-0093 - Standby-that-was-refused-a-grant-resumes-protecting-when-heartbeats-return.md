---
id: TASK-0093
title: Standby that was refused a grant resumes protecting when heartbeats return
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T23:53:05Z'
updated_date: '2026-12-15T05:36:33Z'
labels:
  - hardening
  - wave-4
  - parked
  - mvp
dependencies: []
priority: high
ordinal: 92000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0066. A detector whose claim is refused or cannot reach the witness keeps the apply lock and retries forever: it never acks again, even if the heartbeats come back (a transient witness or replication blip becomes a permanent outage of the primary's output). Fail-closed is correct for safety; liveness needs a way back (release the lock when heartbeats resume and no grant was taken), or a reseed (wave-4 re-protect).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Journey: detection while the witness is unreachable, then the witness and the heartbeats return: the primary's output resumes without an operator and protection is back (fresh standby, re-seeded); never two emitters
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0109: acks now stop through a sticky flag set under the apply lock (receiver::stop_acks), not through holding the lock; the main loop refuses a batch after it ('refused <E> acks-stopped') and ends the replication stream. A way back means clearing that flag on purpose (only while no grant was taken), and the primary must reconnect (the stream ended). Also: the detector now expires only on an empty socket (late heartbeats count as heard).

Fable backlog refinement 2026-12-14: medium, ACs added. Since TASK-0112 the redo and the device-state load run while the claim is out, so a standby whose claim was refused has spent its one load: there is no way back to applying in that process. The way back is a restart as a fresh standby and a new seed (TASK-0134, TASK-0138); until then the primary holds (or goes sole holder, TASK-0136).

Fable backlog refinement 2 (2026-12-15): high, mvp. receiver.rs run_detector: once a probe goes unanswered the standby calls stop_acks (sticky), loads the device state and loops in claim_until_granted every 100 ms for good. With the witness as second detector (TASK-0150, accepted) a refusal becomes the normal answer to every replication-link blip of 50 ms or more while the witness still hears the primary: each such blip would leave a standby that never acks again, the primary holds for --unprotected-after (1 s) and then needs a full re-seed. Two parts: (1) the witness's 'primary is alive' answer must come before stop_acks, like the answered probe today (design of TASK-0150; say so there); (2) what this task keeps: a standby that did stop acks and was refused or could not reach the witness gets back to protecting without an operator (restart as a fresh standby and re-seed, TASK-0134/0138), and its stale claim can never be granted after the primary's term bump (TASK-0136).

forward-carried from TASK-0150: part (1) is done: the standby asks the witness BEFORE stop_acks; a refusal or an unreachable witness leaves it applying and acking (pocj-refused-isolate: refused, committed newer batches, promoted later). stop_acks now only follows a grant, so a refused claim no longer costs a standby. What remains here is a standby that was granted but... (cannot happen without promotion) - re-check whether this task is now only TASK-0134/0138's reseed.

Clarification of the note above: after TASK-0150 acks stop only on a grant, and a grant always leads to promotion, so the 'refused after stop_acks' dead standby no longer arises. What this task still covers is a standby that lost its stream for other reasons and needs a reseed (TASK-0134/0138).

Part landed (merge a665c18, gate e2e exit 0 at 421 s on the branch tip): witness 'lease' request; a receiver whose stream ended asks the lease every 250 ms and ends resync-needed when another node holds a later term (its own later term is its grant); every resync path (stale-term claim, that lease, a hello of a later term) exits 3. weather-data-down-kill now asks for exit 3 (seen: refused stale-term 57 ms after the kill, exit 3). After TASK-0150 a refused/unanswered claim leaves the standby applying, so the only ways out are: back to applying (refusal, or heartbeats return before the primary goes sole: its in-flight batch is acked) or exit 3 to be re-seeded. AC1's journey (reprotect-witness-return) lands with TASK-0138, whose re-seed it needs. Known gap: a grant followed by a failed promotion (redo/load/cont error) ends the detector exit 1 with the primary fenced: an outage needing an operator; not addressed (the grant made it the authority).

AC1 met by reprotect-witness-return (merge e75c6d5, 3 of 3): witness and replication cut, standby claim-failed, primary sole-failed and held; witness back (primary link 200 ms first): primary granted term 2 and served on, standby refused stale-term, exit 3, never granted; replication back, fresh standby re-seeded (unprotected -> re-protected 1.13-1.23 s), then a failover by the detector, checker PASS (no two emitters), gate oracle PASS.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
A standby either goes back to applying (refusal, or heartbeats back before the sole grant) or exits 3 to be re-seeded (stale-term claim, lease moved after its stream ended, hello of a later term); re-seeded by TASK-0138. Gap: a grant followed by a failed promotion is still an outage.
<!-- SECTION:FINAL_SUMMARY:END -->
