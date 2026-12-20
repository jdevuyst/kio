//go:build conversion_negative

package main

import (
	alpha "generic_shell_host/shell_alpha"
	beta "generic_shell_host/shell_beta"
)

func conversionMustNotCompile() {
	var value alpha.SumAValue[int32, string]
	_ = beta.SumAValue[int32, string](value)
}
