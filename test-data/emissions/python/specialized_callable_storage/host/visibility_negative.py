from consumer import pkg, read_only, write_only

pkg.api.WriteOnly.get(write_only)
pkg.api.ReadOnly.mk(47)
reveal_type(read_only.payload)
