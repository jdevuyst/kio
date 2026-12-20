package main

import (
	artifact "driver/artifact"
	"fmt"
	"reflect"
)

type host struct{ events *[]string }

func (host) I32ToKio(value int32) int32  { return value }
func (host) I32FromKio(value int32) int32 { return value }
func (h host) Echo(value artifact.EchoValue) artifact.EchoResult {
	*h.events = append(*h.events, "echo")
	return value
}

type storage struct{ value artifact.Value }

func box[T any](value artifact.Value) artifact.Box[T] {
	return artifact.UnsafeBoxFromNative[T](&storage{value})
}

func main() {
	events := []string{}
	pkg := artifact.New[int32](host{&events})
	payload := pkg.Api.ProductValue()
	input := box[artifact.ProductValueResult[int32]](pkg.Api.ProductValueResultView().Prepare(payload).Erase())
	output := pkg.Api.ConcreteProduct(input)
	product := pkg.Api.ProductValueResultView().Native(output.UnsafeNative().(*storage).value)
	if product.F0 != 11 || product.F1 != 22 || product.F2 != 33 {
		panic("concrete product")
	}

	type numberIndex = artifact.AtomIndex[int32]
	type pairIndex = artifact.AtomIndex[artifact.Product[int32, int32]]
	type indexedProduct = artifact.Product[artifact.Prepared[numberIndex], artifact.Prepared[pairIndex]]
	nested := artifact.Product[int32, artifact.Product[int32, int32]]{F0: 11, F1: artifact.Product[int32, int32]{F0: 22, F1: 33}}
	prepared := indexedProduct{F0: artifact.PrepareAtom(nested.F0), F1: artifact.PrepareAtom(nested.F1)}
	checkProduct := func(value artifact.Box[indexedProduct], label string) {
		decoded := pkg.Api.ProductValueTypeArgument1View[numberIndex, pairIndex]().Native(value.UnsafeNative().(*storage).value)
		actual := artifact.Product[int32, artifact.Product[int32, int32]]{F0: artifact.NativeAtom[int32](decoded.F0.Erase()), F1: artifact.NativeAtom[artifact.Product[int32, int32]](decoded.F1.Erase())}
		if !reflect.DeepEqual(actual, nested) {
			panic(label)
		}
	}
	generic := pkg.Api.Product(box[indexedProduct](pkg.Api.ProductValueTypeArgument1View[numberIndex, pairIndex]().Prepare(prepared).Erase()))
	checkProduct(generic, "generic product")
	callbackCalls := 0
	callback := func(value artifact.Box[indexedProduct]) artifact.Box[indexedProduct] {
		callbackCalls++
		events = append(events, "callback")
		return value
	}
	called := pkg.Api.Callback(callback, generic)
	later := pkg.Api.Returned(called)
	if callbackCalls != 1 {
		panic("callback count")
	}
	checkProduct(later(), "returned product")
	checkProduct(later(), "repeated returned product")
	if !reflect.DeepEqual(events, []string{"echo", "echo", "callback"}) {
		panic(events)
	}

	values := []artifact.SumValueInput[int32]{
		artifact.NewSumValueInputCase1[int32](11),
		artifact.NewSumValueInputCase2[int32](22),
		artifact.NewSumValueInputCase3[int32](33),
	}
	for index, value := range values {
		input := box[artifact.SumValueResult[int32]](pkg.Api.SumValueResultView().Prepare(pkg.Api.SumValue(value)).Erase())
		output := pkg.Api.ConcreteSum(input)
		sum := pkg.Api.SumValueResultView().Native(output.UnsafeNative().(*storage).value)
		switch arm := sum.Case().(type) {
		case artifact.SumValueResultCase1[int32]:
			if index != 0 || arm.Value() != 11 {
				panic("first")
			}
		case artifact.SumValueResultCase2[int32]:
			if index != 1 || arm.Value() != 22 {
				panic("middle")
			}
		case artifact.SumValueResultCase3[int32]:
			if index != 2 || arm.Value() != 33 {
				panic("last")
			}
		default:
			panic("wrong sum row")
		}
	}
	fmt.Println("host constructor substitution ok")
}
