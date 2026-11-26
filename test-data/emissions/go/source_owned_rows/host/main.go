package main

import (
	"fmt"

	k "kio/pkg-realpack"
)

type host struct{}

func (host) TextToKio(value string) string  { return value }
func (host) TextFromKio(value string) string { return value }

func (host) Lookup(id string) k.Reply[string] {
	if id == "1" {
		return k.NewReplyRecord(k.Record[string]{Name: "Ada", Email: "ada@example.test"})
	}
	return k.NewReplyMissing[string](k.Unit{})
}

func main() {
	pkg := k.New[int64, string](host{})
	if pkg.Api.KeepClock(17) != 17 {
		panic("host clock round trip")
	}
	var found k.Reply[string] = pkg.Api.Find("1")
	if value, ok := found.Case().(k.ReplyRecord[string]); !ok || value.Value().Email != "ada@example.test" {
		panic("named result")
	}
	var missing k.AnonymousResult[string] = pkg.Api.Anonymous("0")
	if _, ok := missing.Case().(k.AnonymousResultMissing[string]); !ok {
		panic("anonymous result")
	}
	if _, ok := missing.Case().(k.ReplyMissing[string]); !ok {
		panic("same native row")
	}
	calls := 0
	value := k.Open[string, func(int) int]{Name: "Ada", F1: func(x int) int { calls++; return x + 1 }}
	recovered := pkg.Api.Identity(value)
	if recovered.Name != "Ada" || calls != 0 || recovered.F1(4) != 5 || calls != 1 {
		panic("generic row tail")
	}
	fmt.Println("ok")
}
