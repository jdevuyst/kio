# stress-parallel — wall-clock sanity fixture

This is a manual timing fixture. The [corpus scanner](../../../ci/src/corpus.rs)
finds cases by `expected.exit`. This directory contains a generator and
instructions, with no case files.

Generate the corpus — `gen.py` writes a `pkg.pkg.kio` (with a
`build { ... }` block) plus the markdown tree, so this directory
becomes a docs-only Kio package:

```sh
python3 test-data/kiodoc-cases/stress-parallel/gen.py 200
```

Run `kio doc check` over the generated package and compare wall
time across thread counts. `kio doc check` reads the package
file's build block, so it must run from inside the package
directory:

```sh
cd test-data/kiodoc-cases/stress-parallel
time RAYON_NUM_THREADS=1 ../../../kio-rs/target/release/kio doc check
time RAYON_NUM_THREADS=8 ../../../kio-rs/target/release/kio doc check
```

The eight-thread run should finish noticeably faster on a
multi-core machine; that's the wall-clock sanity check this
fixture exists to demonstrate. The corpus is deliberately not
committed to the goldens corpus: each snippet is trivially valid
(`pub fn item0(...)`, for example, calls the three host functions) and the
test would just measure the typer's tiny constant overhead, not
the per-snippet path.
