package main

import (
	"fmt"

	k "kio/pkg-realpack"
)

var _ = k.Contact{Name: k.Unit{}, Email: k.Unit{}}
var _ = k.Contact_{Title: k.Unit{}, Phone: k.Unit{}}

func main() { fmt.Println("ok") }
