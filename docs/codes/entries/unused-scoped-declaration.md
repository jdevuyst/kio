# unused-scoped-declaration

A declaration with restricted visibility is unreachable.

A declaration exported with `pub(path)` has a bounded set of possible callers. Kio found no reachable use within that scope. Check the intended caller and its imports. Remove the declaration if it has no remaining purpose.
