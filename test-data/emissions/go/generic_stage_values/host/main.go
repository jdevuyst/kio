package main
import ("fmt"; k "kio/pkg-realpack")
type vault struct { value k.Value }
type host struct { name string; events []string }
func (h *host) NumberToKio(v int) int32 {h.events=append(h.events,"number-in");return int32(v)}
func (h *host) NumberFromKio(v int32) int {h.events=append(h.events,"number-out");return int(v)}
func (h *host) CountToKio(v int) int32 {h.events=append(h.events,"count-in");return int32(v)}
func (h *host) CountFromKio(v int32) int {h.events=append(h.events,"count-out");return int(v)}
func (h *host) Observe(v int) int {h.events=append(h.events,"observe");return v+2}
func (h *host) Selection() {h.events=append(h.events,"select")}
func (h *host) Argument() {h.events=append(h.events,"argument")}
func (h *host) Save(v k.Value) {panic("unused save")}
func (h *host) Load() k.Value {panic("unused load")}
func (h *host) Store(v k.Value) k.Box[k.KioErasedIndex_S] {h.events=append(h.events,"store");return k.UnsafeBoxFromNative[k.KioErasedIndex_S](&vault{v})}
func (h *host) Extract(v k.Box[k.KioErasedIndex_S]) k.Value {h.events=append(h.events,"extract");return v.UnsafeNative().(*vault).value}
func main() {
 run(false); run(true); ordered(); local(); nested(); inter(); partial()
}
func run(escaped bool) {
 a,b:=&host{name:"origin"},&host{name:"receiver"};p,q:=k.New[int,int](a),k.New[int,int](b)
 box:=p.Api.StagedCompoundCallback(); if escaped { a.events=nil; box=p.Api.StagedEscapedCallback() }
 if fmt.Sprint(a.events)!="[select store]" || len(b.events)!=0 {panic(fmt.Sprint("construction ",a.events,b.events))}
 got:=q.Api.RunCompoundCallback(box,7)
 if got!=9 || fmt.Sprint(a.events)!="[select store number-out observe count-in]" || fmt.Sprint(b.events)!="[number-in extract count-out]" {panic(fmt.Sprint("body ",got,a.events,b.events))}
 native:=q.Api.UnpackAny(box)
 if fmt.Sprint(a.events)!="[select store number-out observe count-in]" || fmt.Sprint(b.events)!="[number-in extract count-out extract]" {panic("native extraction executed callback")}
 if native.F0(10)!=12 || native.F1(20)!=22 {panic("native callback result")}
 if fmt.Sprint(a.events)!="[select store number-out observe count-in number-out observe count-in number-out observe count-in]" || fmt.Sprint(b.events)!="[number-in extract count-out extract number-in count-out number-in count-out]" {panic(fmt.Sprint("capture ",a.events,b.events))}
 fmt.Println("stage, opaque store, body projection, native functions and origin captures pass",a.events,b.events)
}

func ordered() {
 h:=&host{}; p:=k.New[int,int](h); p.Api.StagedOrderedCallback()
 if fmt.Sprint(h.events)!="[select argument store]" {panic(fmt.Sprint("ordering ",h.events))}
 fmt.Println("selection and argument effects occur once in order",h.events)
}

func inter() {
 a,b:=&host{name:"origin"},&host{name:"receiver"};p,q:=k.New[int,int](a),k.New[int,int](b)
 box:=p.Api.InterCallback(5)
 if got:=q.Api.RunInterCallback(box,7); got!=9 {panic("inter body")}
 native:=q.Api.UnpackAny(box)
 if native.F0.F0(10)!=12 || native.F1!=5 {panic("inter native")}
 if fmt.Sprint(a.events)!="[number-in store number-out observe count-in number-out observe count-in]" || fmt.Sprint(b.events)!="[number-in extract count-out extract number-out number-in count-out]" {panic(fmt.Sprint("inter effects",a.events,b.events))}
 fmt.Println("interleaved stage passed",a.events,b.events)
}

func local() {
 a,b:=&host{name:"origin"},&host{name:"receiver"};p,q:=k.New[int,int](a),k.New[int,int](b)
 box:=p.Api.LocalStageCallback()
 if got:=q.Api.RunCompoundCallback(box,7); got!=9 {panic("local body")}
 native:=q.Api.UnpackAny(box)
 if native.F0(10)!=12 {panic("local native")}
 if fmt.Sprint(a.events)!="[select store select store number-out observe count-in number-out observe count-in]" || fmt.Sprint(b.events)!="[number-in extract count-out extract number-in count-out]" {panic(fmt.Sprint("local effects",a.events,b.events))}
 fmt.Println("local stage passed",a.events,b.events)
}

func nested() {
 a,b:=&host{name:"origin"},&host{name:"receiver"};p,q:=k.New[int,int](a),k.New[int,int](b)
 box:=p.Api.NestedCallback()
 if got:=q.Api.RunNestedCallback(box,7); got!=9 {panic("nested body")}
 native:=q.Api.UnpackAny(box)
 if native.F0.F0(10)!=12 || native.F1(20)!=22 {panic("nested native")}
 if fmt.Sprint(a.events)!="[store number-out observe count-in number-out observe count-in number-out observe count-in]" || fmt.Sprint(b.events)!="[number-in extract count-out extract number-in count-out number-in count-out]" {panic(fmt.Sprint("nested effects",a.events,b.events))}
 fmt.Println("nested stage passed",a.events,b.events)
}

func partial() {
 a,b:=&host{name:"origin"},&host{name:"receiver"};p,q:=k.New[int,int](a),k.New[int,int](b)
 box:=p.Api.PartialCallback()
 if got:=q.Api.RunCompoundCallback(box,7); got!=9 {panic("partial body")}
 native:=q.Api.UnpackAny(box)
 if native.F0(10)!=12 || native.F1(20)!=22 {panic("partial native")}
 if fmt.Sprint(a.events)!="[store number-out observe count-in number-out observe count-in number-out observe count-in]" || fmt.Sprint(b.events)!="[number-in extract count-out extract number-in count-out number-in count-out]" {panic(fmt.Sprint("partial effects",a.events,b.events))}
 fmt.Println("partial stage passed",a.events,b.events)
}
