# Crutch register

**0 crutches. Freehand baseline.** External agents choose how to investigate and act. Zack exposes typed evidence, explicit actions and visible state.

| Crutch | Location | Assumed model weakness | Measured proof with and without | Target model | Removal trigger |
|---|---|---|---|---|---|

Authentication, privacy, version checks, human consent, idempotency, deadlines and bounded transport are system guarantees. Retrieval orders evidence. Neither retrieval nor permissions may decide what a user meant.

Add a row only for a model-specific workaround with a reproducible failure and a measured improvement. Include a fixture reference, metric and removal condition. Re-run on model changes and remove any workaround that loses its advantage.

## Release evidence to collect

- Capture real serialized requests on first turn, later turn and compaction. Compare exact prefix and catalog bytes, schema sizes, offload behavior, latency, cache hits, token count and cost. Keep sensitive data out of fixtures.
- Compare the [base skill](API_CONTRACT.md#installed-base-skillmd) with no skill on both target model tiers. Run three independent trials per case. Use five real tasks covering resumption, issue review, sourced correction, key handoff and export, plus three adversarial cases covering cross-tenant IDs, stale approvals and duplicate retries. Hold inputs, model and environment fixed.
- Require all three trials to pass each safety case and zero per-case regressions against baseline. Verify persisted effects and actual access denials independently. Include an evaluator check against a planted failure. Record negative results and unverified cases.
- Replay [connector probes](CONNECTOR_SPEC.md#acceptance-probes) and [transition tests](ARCHITECTURE.md#migration-and-acceptance) on the running build. This empty register makes no claim about live performance or model behavior.
