package main

import (
	"fmt"

	artifact "driver/artifact"
)

type host struct{}

func (host) C() {
	fmt.Println("host a._c")
}

func (host) A_C() {
	fmt.Println("host a_.c")
}

func main() {
	pkg := artifact.New(host{})
	pkg.A.CallHost()
	pkg.A_.CallHost()
	pkg.A.BC()
	fmt.Println("module a.b_c")
	pkg.A.B.C()
	fmt.Println("module a/b.c")
}
