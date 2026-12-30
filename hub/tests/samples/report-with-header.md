---
status: completed
summary: "Fixed the report header check"
checks:
  - cmd: "make check"
    exit: 0
review:
  verdict: approved
  commit: "1a2b3c4"
  p0: 0
  p1: 1
follow_up_notes:
  - note: "Remove the unused flag"
    file: "hub/src/messages/reports.rs"
---

PR opened. The report header check now refuses a completed report
with no passing check, and the sample above shows the header it
reads. Checks pass, and the review approved the commit with one
p1 note left for later.
