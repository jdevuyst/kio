# hkt_transform_pipeline

This castle models a fixed transform pipeline for form events. Three checked-in
events are normalized, scored, routed, and summarized with the higher-kinded
instance dictionaries from the `hkt` POC package. The package has no stdin; the
fixture is the source-level event set in `pipeline/stages.kio`.

The program runs the same pipeline twice, first with `Box` for the audited
path and then with `Identity` for the baseline. Each summary reports the
transformed samples, the total score, and the number of approved events.

What this adds to the corpus: this is a dependency-integrated castle that uses
a POC package as a library rather than copying its demonstration. It stresses
dictionaries for `Box` and `Identity`, polymorphic newtype payloads, dependency
imports, do-block lowering, labels/records, host arithmetic, boolean routing,
and string rendering across all eight host backends.
