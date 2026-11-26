package main

import (
 "fmt"
 "strings"
 "kio/pkg-alpha"
 "kio/pkg-beta"
)
type host struct { label string; calls *[]string }
func (h host) Alpha() { *h.calls = append(*h.calls, h.label+":alpha") }
func (h host) Beta() { *h.calls = append(*h.calls, h.label+":beta") }
func main() {
 var calls []string
 alpha.New(host{"alpha", &calls}).Api.Run()
 beta.New(host{"beta", &calls}).Api.Run()
 if strings.Join(calls, ",") != "alpha:alpha,beta:beta" { panic("package dispatch mismatch") }
 fmt.Println("two native packages ok")
}
