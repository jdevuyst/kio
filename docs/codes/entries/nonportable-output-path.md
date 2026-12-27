# nonportable-output-path

An output path may overlap another output or a dependency source on another filesystem.

For build targets, `out/Render` and `out/render` can be separate directories
on one disk and the same directory on another. Give each target a distinct
output name. Keep a local dependency such as `vendor/foo/` outside both
directories Kio writes to, `deps/orig/foo/` and `deps/remapped/foo/`. The
[package path rules](../../../specs/package.md#filesystem-path-conflicts)
explain how Kio checks the paths where the command actually runs.
