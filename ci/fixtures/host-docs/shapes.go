package greeter

type Product[T0, T1 any] struct {
	F0 T0
	F1 T1
}

type PairResult = Product[int32, string]

type kioCase interface {
	kioCaseMarker()
}

type kioRow[R any] interface {
	zeroCase(R) kioCase
}

type KioSum[R kioRow[R]] struct {
	stored kioCase
}

func (value KioSum[R]) Case() kioCase {
	if value.stored != nil {
		return value.stored
	}
	var row R
	return row.zeroCase(row)
}

type choiceRow struct{}

func (choiceRow) zeroCase(choiceRow) kioCase {
	return choiceCase0{}
}

type ChoiceResult = KioSum[choiceRow]

type ChoiceResultCase1 = interface {
	kioCase
	Value() string
}

type choiceCase0 struct {
	value string
}

func (choiceCase0) kioCaseMarker() {}

func (value choiceCase0) Value() string {
	return value.value
}

func NewChoiceResultCase1(value string) ChoiceResult {
	return KioSum[choiceRow]{stored: choiceCase0{value: value}}
}

type ChoiceResultCase2 = interface {
	kioCase
	Value() int32
}

type choiceCase1 struct {
	value int32
}

func (choiceCase1) kioCaseMarker() {}

func (value choiceCase1) Value() int32 {
	return value.value
}

func NewChoiceResultCase2(value int32) ChoiceResult {
	return KioSum[choiceRow]{stored: choiceCase1{value: value}}
}
