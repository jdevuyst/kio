package main

import (
	"fmt"
	"main_"
)

func main() {
	main_.New(struct{}{}).Api.Echo()
	fmt.Println("readable dependency")
}
