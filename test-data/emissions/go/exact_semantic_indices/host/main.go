package main

import (
	"fmt"
	p "kio/pkg-realpack"
)

type numberIndex = p.Index_api__Number[int]
type countIndex = p.Index_api__Count[int]
type textIndex = p.Index_api__Text[string]

type host struct{}

func (host) NumberToKio(value int) int32   { return int32(value + 100) }
func (host) NumberFromKio(value int32) int { return int(value) - 100 }
func (host) CountToKio(value int) int32    { return int32(value + 1000) }
func (host) CountFromKio(value int32) int  { return int(value) - 1000 }

type storage struct{ value p.Value }

func check(ok bool, subject string) {
	if !ok {
		panic(subject)
	}
}

func main() {
	pkg := p.New[int, int, string](host{})
	var box p.Box[numberIndex] = pkg.Api.Box.Mk(pkg.Api.NumberView().Prepare(11))
	check(pkg.Api.ReadNumber(box) == 11, "generic constructor binds its input index")
	check(pkg.Api.ReadCount(pkg.Api.Box.Mk(pkg.Api.CountView().Prepare(13))) == 13, "same Go type retains Count adapter")
	check(pkg.Api.ReadNumber(pkg.Api.Number(17)) == 17, "Kio constructor preserves Number")
	check(pkg.Api.ReadCount(pkg.Api.Count(19)) == 19, "Kio constructor preserves Count")

	raw := &storage{pkg.Api.NumberView().Prepare(23).Erase()}
	vault := p.UnsafeVaultFromNative[int](raw)
	crate := p.UnsafeCrateFromNative[int](raw)
	partial := p.UnsafeBiFromNative[string, int](raw)
	fromVault := pkg.Api.Applied.Mk(pkg.Api.VaultView[numberIndex]().Prepare(p.UnsafeVaultFromNative[numberIndex](raw)))
	fromCrate := pkg.Api.Applied.Mk(pkg.Api.CrateView[numberIndex]().Prepare(p.UnsafeCrateFromNative[numberIndex](raw)))
	fromPartial := pkg.Api.Applied.Mk(pkg.Api.BiView[textIndex, numberIndex]().Prepare(p.UnsafeBiFromNative[textIndex, numberIndex](raw)))
	for _, recovered := range []any{
		pkg.Api.ReadVault(fromVault).UnsafeNative(),
		pkg.Api.ReadCrate(fromCrate).UnsafeNative(),
		pkg.Api.ReadPartial(fromPartial).UnsafeNative(),
		pkg.Api.ReadVault(pkg.Api.Vault(vault)).UnsafeNative(),
		pkg.Api.ReadCrate(pkg.Api.Crate(crate)).UnsafeNative(),
		pkg.Api.ReadPartial(pkg.Api.Partial(partial)).UnsafeNative(),
	} {
		check(recovered == raw, "opaque application storage identity")
		check(pkg.Api.NumberView().Native(recovered.(*storage).value) == 23, "host-owned extraction preserves payload")
	}

	empty := pkg.Api.List_.Mk(p.NewListMkArg0Case1[numberIndex](p.Unit{}))
	var list p.List[numberIndex] = pkg.Api.List_.Mk(p.NewListMkArg0Case2[numberIndex](p.ListMkArg0Case2Value[numberIndex]{pkg.Api.NumberView().Prepare(31), empty}))
	opened := pkg.Api.List_.Get(list)
	cons := opened.Case().(p.ListGetResultCase2[numberIndex]).Value()
	check(pkg.Api.ReadNumber(pkg.Api.Box.Mk(cons.F0)) == 31, "generic recursive projection preserves index")
	_, nilTail := pkg.Api.List_.Get(cons.List).Case().(p.ListGetResultCase1[numberIndex])
	check(nilTail, "generic recursive tail")
	check(pkg.Api.ReadList(list).Case().(p.ReadListResultCase2[int]).Value().F0 == 31, "generic recursive value reaches concrete Kio projector")
	kioList := pkg.Api.List(p.NewListArg0Case2[int](p.ListArg0Case2Value[int]{37, empty}))
	check(pkg.Api.ReadList(kioList).Case().(p.ReadListResultCase2[int]).Value().F0 == 37, "Kio recursive constructor")
	var tree p.Tree[numberIndex] = pkg.Api.Tree(p.NewTreeArg0Case1[int](p.Unit{}))
	_, emptyTree := pkg.Api.ReadTree(tree).Case().(p.ReadTreeResultCase1[int])
	check(emptyTree, "distinct recursive declaration")
	var branch p.Branch[numberIndex] = pkg.Api.Branch(p.NewBranchArg0Case1[int](39))
	var grove p.Grove[numberIndex] = pkg.Api.Grove(p.NewGroveArg0Branch[int](branch))
	recoveredBranch := pkg.Api.ReadGrove(grove).Case().(p.ReadGroveResultBranch[int]).Value()
	check(pkg.Api.ReadBranch(recoveredBranch).Case().(p.ReadBranchResultCase1[int]).Value() == 39, "mutually recursive declarations execute through both roots")

	bottom := pkg.Api.NestQuad(p.NewNestQuadArg0Case1[int](p.Unit{}))
	middle := pkg.Api.NestPair(p.NewNestPairArg0Case2[int](p.NestPairArg0Case2Value[int]{p.Product[int, int]{43, 47}, bottom}))
	var nest p.Nest[numberIndex] = pkg.Api.Nest(p.NewNestArg0Case2[int](p.NestArg0Case2Value[int]{41, middle}))
	first := pkg.Api.ReadNest(nest).Case().(p.ReadNestResultCase2[int]).Value()
	check(first.F0 == 41, "nonregular recursive first head")
	second := pkg.Api.ReadNestPair(first.Nest).Case().(p.ReadNestPairResultCase2[int]).Value()
	check(second.F0.F0 == 43 && second.F0.F1 == 47, "nonregular recursive changed argument")
	regenerated := pkg.Api.Nest_.Mk(pkg.Api.Nest_.Get(nest))
	check(pkg.Api.ReadNest(regenerated).Case().(p.ReadNestResultCase2[int]).Value().F0 == 41, "generic nonregular public members")
	check(pkg.Api.ReadWrap(pkg.Api.Wrap(53)) == 53, "ignored Const argument is finite")
	check(pkg.Api.ReadWrap(pkg.Api.Wrap_.Mk(59)) == 59, "ignored Const argument keeps native constructor")
	check(pkg.Api.Reveal(pkg.Api.Hide(61)) == 61, "hidden existential stays behind public operations")
	stages, projections := 0, 0
	continuation := func() func(p.Product[p.Prepared[numberIndex], p.Value]) p.Value {
		stages++
		return func(payload p.Product[p.Prepared[numberIndex], p.Value]) p.Value {
			projections++
			return payload.F0.Erase()
		}
	}
	for _, number := range []int{67, 71} {
		projected := pkg.Api.Hidden.Get(pkg.Api.Hide(number), continuation)
		check(pkg.Api.NumberView().Native(projected) == number, "native existential continuation retains public index")
	}
	check(stages == 2 && projections == 2, "existential projection executes exactly one hidden stage and continuation")

	fmt.Println("exact semantic indices: constructors, opaque applications and recursion pass")
}
