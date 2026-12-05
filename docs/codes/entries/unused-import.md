# unused-import

Package code does not use this import.

Remove the unused selection from the import list, or remove the whole import if you no longer use it. A reference in a type annotation or a macro can make an import necessary. A documentation link can still refer to the unused binding. When the warning points to such a link, update it along with the import.

To allow unused imports for one check, run `kio check --ignore-warning unused-import`. Other warnings still appear.
