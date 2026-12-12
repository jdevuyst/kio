# unrecorded-signature-break

A public contract changed without a signature record.

Run `kio sig status` in the package to see how its public contract differs from the last sealed version. Restore the contract if the change was accidental. For an intentional break, review the affected clients and record the change with `kio sig stage --force` before sealing it.
