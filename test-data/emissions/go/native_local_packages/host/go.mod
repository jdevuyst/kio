module driver

go 1.27

require (
 kio/pkg-alpha v0.0.0
 kio/pkg-beta v0.0.0
)
replace kio/pkg-alpha => ../workdir/out/go
replace kio/pkg-beta => ./beta/out/go
