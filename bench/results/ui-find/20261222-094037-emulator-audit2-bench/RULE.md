Fixed before the run. Repo rule (bench/results/phase1-signoff/AUDIT.md:102-105): a ratio is CONFIRMED if the claim, at its stated
precision, overlaps the min-max over every same-session stock/adb2 median pairing; a claim below the range is reported as beaten.
Absolute ms figures are listed next to the measured arm medians. Acceptance claims (warm <= 20 ms; cold faster than stock) are
judged separately on both adb2 arm medians. INVALID when: load1 >= 8 in an arm, stock drift > 15%, adb2 arm drift > 15%,
sd > 25% of the mean, or a cmp/route check failed.
Added before the second full run, after the first was contaminated: an arm with any rustc process sampled in it is INVALID, whatever its numbers.
Amended before the third full run: "rustc" above now means any cargo, rustc, clippy, nextest or test-binary process.
Discard rule, same for every arm: if any of a case's arms fails a gate, the case is dropped from all four arms and repeated.
