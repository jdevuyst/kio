# Emission cases

`test-data/emissions/` holds backend-specific evidence about generated host artifacts. It has exactly two subjects:

- a public host interface that independently authored host code can use; or
- a durable generated-artifact fact required by a backend spec or justified by a recorded measurement.

Language, diagnostic, and runtime semantics stay in cross-implementation goldens. Emission cases supplement that coverage; they never satisfy a runtime cell in `audit-backend-completeness`.

## Layout

Cases use one backend bucket and one case directory:

```text
test-data/emissions/<backend>/<case>/
  HOST_INTERFACE | ARTIFACT_SHAPE
  workdir/
    <package>.pkg.kio
    ... Kio modules ...
  host/                         # HOST_INTERFACE only
  run.sh
  expected.stdout
  expected.exit
  expected.stderr.ignore | expected.stderr.grep | expected.stderr
```

Each per-backend spec in [`specs/backends/`](../../specs/backends/README.md) has a matching backend bucket with at least one `HOST_INTERFACE` case. The filesystem is the case registry.

Every case satisfies all of these structural rules:

- It is a direct child of `test-data/emissions/<backend>/`.
- It contains exactly one empty subject marker: `HOST_INTERFACE` or `ARTIFACT_SHAPE`.
- `workdir/` contains one root `*.pkg.kio`. Its target has the same name and backend as the bucket. Only a `HOST_INTERFACE` comparison may add named targets for that backend, each with its own output directory. Keep target headers on one line.
- A `HOST_INTERFACE` case may build additional packages. Each nested manifest declares only the backend-named target. The host must also exercise the root artifact.
- `run.sh` is the only execution file. There is no `run.args`, `run.test-only`, `run.check-only`, `KNOWN_FAILING`, or `oracles/` directory.
- `expected.exit` is exactly `0`, with or without a final newline, and exactly one stderr-policy file is present.
- The case is self-contained and portable. It names no checkout, home, scratch, or machine-specific path.

Each `run.sh` has a non-empty leading `# SUBJECT: ...` comment after its shebang, stating the generated-host fact it proves. A `# CONTRACT: ...` line may name the backend-spec heading or recorded measurement that makes the assertion durable. The script uses `$KIO_BIN` for the selected compiler, preserves the harness-provided `PATH`, and invokes native compilers by bare command name so compiler admission remains in force. It does not invoke `$KIO_RUNNER`; the emissions orchestrator supplies a rejecting runner as a tripwire because the case owns its host/artifact assertion.

Run cases through the harness. Each invocation starts in a private copy of
the whole case, including `workdir/` and any `host/` files. Build there.
Use `TMPDIR` for additional temporary files. Leave cleanup to the harness
so it can retain a failing case for inspection.

```sh
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
```

For a root package with multiple targets, replace the build line with
`"${KIO_BIN:?}" build` to build them all. The client must use every output.

If all work happens inside the package, use `scratch=$PWD/workdir` and
`cd "$scratch"` instead.

The orchestrator also pins `--cache-base` below its own temporary root. Emission builds therefore leave neither `out/` nor a Kio cache in the checked-in case and do not use the machine-shared test-runner artifact cache. Go cases share compiled Go
objects within one emissions invocation. Each case still runs its own host assertions.

For Haskell the harness supplies each invocation with a private Cabal
directory and a configuration with no remote repositories. Leave that
environment in place. Use local packages and libraries supplied with GHC.

## `HOST_INTERFACE`

A `HOST_INTERFACE` case independently exercises the published generated facade
through host-authored source. It can prove public callability and type
relationships; human usability also requires a separate assessment of the
complete host workflow and its public declarations.

- `host/` is required. Normally it contains fixed host-language source authored from `specs/backends/<backend>.md`, not from the artifact produced during the run. A capacity case whose host is mechanically enormous may instead keep fixed public-spec parameters in `host/` and deterministically generate the repeated source from only those parameters; the generator never reads the emitted artifact, and the exception must reduce rather than hide reviewable contract content.
- The host uses the documented public loading, host-record, namespace, type, and package API. It does not reach a private symbol.
- Case code does not read, copy, grep, patch, or parse generated files to discover names, signatures, shapes, fixtures, or compiler arguments. The host compiler/runtime may import, compile, link, or load the generated artifact in the ordinary documented way.
- Changing the emitter's public facade incompatibly makes the unchanged host fail to compile or run. That independence is the conformance oracle.

For each backend supporting `runtime_checks host_boundary`, keep a representative
case that builds the same source with and without checks. Use the same valid
host operations on both artifacts. Check the results and the order of calls
against explicit expectations and compare the two runs. Include callbacks,
re-entry and independent module loads where applicable. Test diagnostics for
invalid calls only on the checked artifact. Other cases can keep one target.

Use this marker for generated-host ABI, public selector collisions, namespace/package coexistence at the host source level, public type relationships, and other host-author operations that a fixed runner protocol cannot independently demonstrate.

## `ARTIFACT_SHAPE`

An `ARTIFACT_SHAPE` case proves a durable property of generated files. `host/` is forbidden.

The assertion must follow from one of:

- a public backend-spec contract such as output paths, required manifests, language modes, or named public files; or
- a portable artifact proxy retained with the recorded measurement that justified an optimization or compiler-resource fix.

The script may inspect the generated tree to assert that fact. It does not pin incidental formatting, private helper names, declaration order, or another implementation detail merely because it is easy to grep. Private invariants that need no filesystem belong in Rust unit or mutation tests. If an old artifact assertion has no durable contract or measurement role, delete it instead of migrating it.

## Boundary with goldens and Kio'

Golden-owned files never read, copy, grep, patch, import, or native-compile generated host-backend files. They pass output directories opaquely to fixed ordinary runner protocols for cross-implementation runtime checks.

Kio' is different: it is a specified backend-neutral phase artifact. Goldens may read or assemble Kio' when its grammar, round trip, verifier, evaluator, or dynamic-load boundary is the subject, and harness-owned phase checks remain valid. Kio' does not belong in this host-backend corpus.

## Running

Run every case for the available backends, take a reproducible sample
of one case per backend, or name one case.

```sh
kio-ci test run emissions
kio-ci test run emissions --sample-cases=1 --case-seed=review
kio-ci test run emissions/rust/callback_name_history --impls=rust
```

Use `--case-coverage=emissions:1` to limit only emissions in a broader run.
See [the launcher guide](../../ci/README.md#check-generated-host-code)
for the checks that still run outside the sample.
