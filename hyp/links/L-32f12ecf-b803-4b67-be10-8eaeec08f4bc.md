---
id: L-32f12ecf-b803-4b67-be10-8eaeec08f4bc
title: Evidence for H-3b595a75
tags: []
archived: false
created_at: 2026-12-16T09:54:46.926894689+00:00
updated_at: 2026-12-16T09:54:46.926899437+00:00
kind: link
from: E-9ebd2538-6c30-412a-b4b3-af7cac19c169
to: H-3b595a75-35e5-40bb-af6a-d3f08280d602
relation: supports
---
Same fix for the sibling plants and standby-side faults (client held after ack K, released on the fence or right after the fault): fence-promote-without-grant 5/5, fence-standby-killed 5/5 PASS, fence-standby-killed-unprotected 5/5 FAIL outcome-mismatch, fence-receiver-killed 3/3 PASS, fence-receiver-killed-exit 3/3 FAIL reply-timeout, each as journey.expected declares, load 78-83