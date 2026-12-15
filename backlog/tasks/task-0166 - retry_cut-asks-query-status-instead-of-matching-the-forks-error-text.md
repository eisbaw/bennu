---
id: TASK-0166
title: retry_cut asks query-status instead of matching the fork's error text
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T19:46:29Z'
updated_date: '2026-12-15T21:55:21Z'
labels:
  - safety
dependencies: []
priority: medium
ordinal: 163000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. supervisor::retry_cut matches the fork's text 'the VM must be running (resume)'; a reworded message resumes a VM an operator or an I/O error stopped. Ask query-status on the failure path.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Unit test with a fake QEMU: a stopped VM is not resumed whatever the error text
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
A failed fused cut and a refusal on a VM someone else stopped both leave the VM paused, so query-status alone could not tell them apart. Fork 920acfeb30b: a failed resume cut resumes the VM it stopped, so the VM is as the command found it. retry_cut: unfused -> retry, cont (as before); fused -> query-status: running -> retry fused (it resumes); stopped (paused, io-error, ...) -> cut, left stopped. Unit test a_retried_cut_resumes_only_a_vm_it_stopped: one reworded error text, paused/io-error/running/unfused. poc-c-production's fail-fused run shows STOP, RESUME, error, query-status running, fused retry, PASS.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
retry_cut decides by query-status; the fork's failed resume cut restores the VM so the status is unambiguous.
<!-- SECTION:FINAL_SUMMARY:END -->
