# Experimental validity

`pulse validate <run.json|capacity.json> [--json]` uses the original observations; it never consults a model. Its outputs separate **measurement** (accounting and consistency), **evidence** (sample coverage and run completion), and **recommendation** (eligibility of an operating point).

- **PASS** means the applicable checks passed, not that an experiment is statistically conclusive.
- **WARNING** means a limitation for some claims; valid descriptive values are retained.
- **FAIL** prevents the associated claim; `validate` exits 2 for measurement inconsistency.
- **UNKNOWN** means missing information. A summary cannot establish raw integrity, and older summaries do not prove observed load.
- **NOT APPLICABLE** distinguishes open-loop ceilings, which an offered arrival rate need not reach.

The legacy `peak_in_flight` counts outstanding spawned tasks. Observed client peak is computed independently by a sweep over recorded worker-side adapter intervals, with a completion ordered before a start at the same timestamp. It counts HTTP-client work, not parallel server decoding. Mean service occupancy divides accumulated adapter service time by the measured wall time; it does not hide the drain period.

A new closed-loop capacity study rejects a request budget smaller than its highest configured concurrency. Full evidence requires all requested repetitions to complete, their warm-ups to pass, report fields to agree with raw observations, and each measured run to reach configured overlap. For operating recommendations, any failure without an explicit error objective is ineligible. If several points pass SLO, the smallest winning observed rate must exceed every other point's largest rate by over 5% across at least two complete repetitions. This conservative policy is not a significance test. The result remains descriptive and null when evidence is incomplete or inconclusive. The SLO pass/fail for observed requests is distinct from this policy.

A P95 with fewer than 20 successes or a P99 with fewer than 100 is the nearest-rank maximum. Larger samples still aren't a guarantee of reliability. Requests sharing queues and caches are not independent experimental replicates. The existing conditional intervals retain the eight independent repeat minimum.

Strict comparison still requires comparable methods. A CPU/GPU treatment is a legitimate descriptive comparison, not a same-environment gate. Known conflicting environment declarations and unverifiable closed-loop load prevent a measured gate from reporting success. Open-loop gates also check arrival-to-completion where covered. The fingerprint is a consistency check, not an authenticated signature.
