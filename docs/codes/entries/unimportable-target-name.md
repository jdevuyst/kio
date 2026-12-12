# unimportable-target-name

A native name interferes with loading the generated library.

The chosen name can resolve to something supplied by the host runtime. For example, Python may import its own `calendar` module when a project expects its generated library. Choose a different name in the target’s `naming` block and update host imports accordingly.
