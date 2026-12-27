# partial-dependency-selection

A dependency you selected shares types or host functions with one you left out. Their definitions can get out of step.

For example, if `east` and `west` each use a type from the other, run `kio dep remap east west` to apply both sets of rules together. This works offline. Omit the names to apply all the rules in the package.

For `fetch` or `update`, list the related dependencies together when you want to fetch their sources or update their pins too. The warning itself only uses local files.
