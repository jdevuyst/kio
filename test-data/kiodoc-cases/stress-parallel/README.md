# Timing parallel documentation checks

Use this manual fixture to compare `kio doc check` with one worker and
with several. The generator writes a new package with a shared harness
and 200 independent snippets by default. Each calls three host functions.
The [corpus scanner](../../../ci/src/corpus.rs) finds cases by
`expected.exit`, so it skips this directory.

Start at the repository root with Rust and a release build of Kio available.
The example uses a temporary directory for the generator and its output.
Pass a different count to increase or decrease the workload.

```sh
(
  set -eu
  kio="$PWD/kio-rs/target/release/kio"
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  printf 'Temporary directory: %s\n' "$work" >&2
  rustc --edition=2024 test-data/kiodoc-cases/stress-parallel/generate.rs -o "$work/generate"
  "$work/generate" "$work/package" 200
  cd "$work/package"
  time env RAYON_NUM_THREADS=1 "$kio" doc check
  time env RAYON_NUM_THREADS=8 "$kio" doc check
)
```

Check that both runs accept the same snippets. Repeat in reverse order
to see how much the filesystem cache affects the comparison. On a machine
with several available cores, the parallel run should finish sooner.
