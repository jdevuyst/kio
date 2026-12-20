package main

import (
	"fmt"

	k "realpack"
)

var _ = k.Contact{Name: k.Unit{}, Email: k.Unit{}}
var _ = k.Contact_{Title: k.Unit{}, Phone: k.Unit{}}

// Each version introduces a shape and a competing source name for the
// other shape. Neither earlier type should move.
var _ k.Contact = k.NameEmailProduct[k.Unit, k.Unit]{}
var _ k.NameEmailProduct_ = k.Product[k.Unit, k.Unit]{}
var _ k.Contact_ = k.TitlePhoneProduct_[k.Unit, k.Unit]{}
var _ k.TitlePhoneProduct = k.Product[k.Unit, k.Unit]{}

func main() { fmt.Println("ok") }
