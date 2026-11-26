package main

import (
    "fmt"
    "testing"
    k "kio/pkg-realpack"
)

func TestNativeGenericSum(t *testing.T) {
    h := &host{}
    p := k.New[int, string](h)
    left := k.NewSumWitnessArg0Case1[int, string]("left")
    leftOut := p.Api.Through(left)
    if arm, ok := leftOut.Case().(k.SumWitnessResultCase1[int, string]); !ok || arm.Value() != "left" { t.Fatalf("left payload %v", leftOut) }
    if got := fmt.Sprint(h.events); got != "[use]" { t.Fatalf("left events %s", got) }
    h.events = nil
    right := k.NewSumWitnessArg0Case2[int, string](7)
    rightOut := p.Api.Through(right)
    if arm, ok := rightOut.Case().(k.SumWitnessResultCase2[int, string]); !ok || arm.Value() != 7 { t.Fatalf("right payload %v", rightOut) }
    if got := fmt.Sprint(h.events); got != "[number-in use number-out]" { t.Fatalf("right events %s", got) }
}
