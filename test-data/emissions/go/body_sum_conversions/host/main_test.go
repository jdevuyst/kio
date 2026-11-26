package main

import (
    "fmt"
    "testing"
    k "kio/pkg-realpack"
)

func TestBodySums(t *testing.T) {
    h := &host{}
    p := k.New[int, int](h)
    p.Api.SaveAny(k.Sum[int, int]{})
    p.Api.IgnoredFirst()
    if got := fmt.Sprint(h.events); got != "[save load number-in]" { t.Fatalf("first: %s", got) }
    h.events = nil
    p.Api.IgnoredSecond()
    if got := fmt.Sprint(h.events); got != "[load count-in]" { t.Fatalf("second: %s", got) }
    h.events = nil
    p.Api.SaveSpine(k.SaveSpineArg0[int, int]{})
    if got := fmt.Sprint(h.events); got != "[number-in save]" { t.Fatalf("save spine: %s", got) }
    h.events = nil
    p.Api.IgnoredSpine()
    if got := fmt.Sprint(h.events); got != "[load]" { t.Fatalf("spine: %s", got) }
    h.events = nil
    p.Api.SaveAny(k.Product[k.Sum[int, int], k.Sum[int, int]]{})
    p.Api.IgnoredNested()
    if got := fmt.Sprint(h.events); got != "[save load number-in count-in]" { t.Fatalf("nested: %s", got) }
}
