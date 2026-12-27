# Restoring a generated tree

A valid artifact answers which files to copy. The command decides where
it can replace files, using the current package. This distinction matters
even if the package and the cached tree have identical bytes to yesterday.

## From a package to a permitted output

[The build driver](../../../kio-rs/src/cmd/build.rs) prepares the current
manifests once and uses the same selected indices for admission and
dispatch. The [planner](../../../kio-rs/src/cmd/build/output_guard.rs)
records every supported target with one relative output, using package
root and unique target name for lookup. Missing, repeated and absolute
destinations and unknown targets do not provide valid paths to a writer.
Check these rejections in every backend before any cache attempt. A
dispatch without a registered output can reach validation of an invalid
target. The binding argument requires that such a dispatch cannot write.

[Layout admission](../../../kio-rs/src/output_layout.rs) checks the
declared trees, prepares directories, repeats the check with their new
identities and places a unique claim for each usable destination. It
inspects the ancestors of each known input, including access paths and
referents, and looks for another target's claim on the ancestors of each
destination. Global errors stop publication. An individual failed claim
blocks [dispatch](../../../kio-rs/src/cmd/build/output_guard/destinations.rs)
at its index.

The driver must also preserve the paths used to reach those identities.
[Path resolution](../../../kio-rs/src/path_comparison.rs) records the
resolved destination, any terminal link and the links traversed on the
way. It keeps directories needed by `..` in an input or a link target.
The writer resolves `..` in its own output path before replacement.
`Layout::validate` checks each output against itself and its peers.
Replacing a directory can remove a required path component. Replacing
a terminal link can remove an entry another path traverses, even if
the two destinations are disjoint. Siblings can share a parent link
when neither replaces it. The same checks protect known input links
and other protected paths in `protect_destinations`. Admission repeats
these comparisons after preparing directories. The Lean model takes
the resulting identities and protected ancestors as inputs.

In [Admission.lean](Admission.lean), nodes are identities resolved by
the filesystem. Aliases therefore have the same claim. A successful
placement supplies the claim at the root and the ancestor checks supply
the other observations in `checked`. The model omits observations of
failed targets that can only cause additional rejections. `separate`
excludes a shared root and either direction of nesting for any two
permitted indices. `excludes_inputs` shows that a destination used for
replacement cannot be among the protected input ancestors.

This argument assumes faithful filesystem operations, a complete input
inventory, stable path resolution during publication and writes confined
to the selected destination. It concerns replacing generated trees.
The temporary claims, creating ancestors and updating cache metadata are
distinct operations. The checks do not lock the filesystem against a
concurrent change of a symlink.

## At the write

Every disk backend, including Kio′, passes its current owner and
destination to `restore_cached_artifact`. [Artifact
restoration](../../../kio-rs/src/cache/artifact.rs) validates the stored
tree, prepares the destination with that owner and skips the cached root
marker when copying. The raw `ArtifactCache::restore` operation on an
arbitrary path has no ownership argument. It is outside the CLI
contract and must never be used to publish a package.

[Owner preparation](../../../kio-rs/src/output_layout/generated.rs)
checks the exact current marker on a populated directory. An empty or
missing directory needs none. A final symlink is replaced as an entry.
The first inspection in the build driver can reject earlier still.
`current_owner` excludes a different owner's marker for every attempt.
`same_admission` proves that a valid cache entry cannot turn a refused
first write into an allowed one.

The actions describe permitted operations, without promising successful
I/O or rollback. A failed copy can leave a partial tree. On a miss or
failed restore each disk emitter uses `TargetIo::prepare` before writing.
That invokes the same inspection again. `retry_check` allows the observed
contents to differ and excludes emission after a failed second
inspection. Comparison and staged checks disable caches before dispatch
and collect the expected tree separately.

[Compiler comparisons](../hosts/admission.rs) exercise each backend on the
same package with a missing, empty, correctly marked, wrongly marked or
unmarked output. Each is tested on a real hit or with caching disabled.
Check the status, hit signal on success and all output paths and bytes.
[Build tests](../../../kio-rs/tests/build_cli.rs) additionally exercise
path identity and newly collected inputs on warm builds.
