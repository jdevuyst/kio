module driver

go 1.27

require (
 alpha v0.0.0
 beta v0.0.0
)
replace alpha => ../workdir/out/go
replace beta => ./beta/out/go
