package main

import (
	"fmt"

	artifact "driver/artifact"
)

type host struct{}

func (host) I32ToKio(value int32) int32 { return value }

func (host) I32FromKio(value int32) int32 { return value }

func main() {
	pkg := artifact.New[int32](host{})
	var left0 int32 = 1
	var left1 int32 = 2
	var right0 int32 = 3
	var right1 int32 = 4
	var left artifact.ABMkResult[int32] = pkg.Api.AB.Mk(artifact.ABMkArg0[int32]{F0: left0, F1: left1, F2: 5})
	var right artifact.AMkResult[int32] = pkg.Api.A.Mk(artifact.AMkArg0[int32]{F0: right0, F1: right1, F2: 6})
	if left.F2 != 5 || right.F2 != 6 {
		panic("newtype alias payload changed")
	}
	fmt.Println(left.F0, left.F1)
	fmt.Println(right.F0, right.F1)
}
