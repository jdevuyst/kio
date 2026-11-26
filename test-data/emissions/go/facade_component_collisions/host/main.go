package main

import (
	"fmt"

	artifact "driver/artifact"
)

func main() {
	pkg := artifact.New(struct{}{})
	pkg.Api.Child_()
	fmt.Println("api.child function")
	pkg.Api.Child.Value()
	fmt.Println("api/child.value")
	child := pkg.Api.Child__.Mk()
	pkg.Api.Child__.Get(child)
	fmt.Println("api.Child members")
	fooBar := pkg.Api.FooBar__.Mk()
	pkg.Api.FooBar__.Get(fooBar)
	fmt.Println("api.Foo_bar members")
	fooExact := pkg.Api.FooBar___.Mk()
	pkg.Api.FooBar___.Get(fooExact)
	fmt.Println("api._Foo_bar members")
	pkg.Foo.Bar.Baz.Value()
	fmt.Println("foo/bar/baz.value")
	pkg.FooBar_.Value()
	fmt.Println("foo_bar.value")
	pkg.FooBar.Value()
	fmt.Println("_foo_bar.value")
	pkg.Api.FooBar_()
	fmt.Println("api.foo_bar")
	pkg.Api.FooBar()
	fmt.Println("api._foo_bar")
}
