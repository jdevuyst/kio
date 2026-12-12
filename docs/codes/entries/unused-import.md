# unused-import

An import supplies no references.

Remove the unused selection from the import list, or remove the whole import if you no longer use it. A reference in a type annotation or a macro can make an import necessary. The warning identifies the particular binding the checker found unused.

To allow unused imports for one check, run `kio check --ignore-warning unused-import`. Other warnings still appear.
