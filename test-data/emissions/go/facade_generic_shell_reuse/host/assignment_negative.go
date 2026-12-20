//go:build assignment_negative

package main

import (
	alpha "generic_shell_host/shell_alpha"
	beta "generic_shell_host/shell_beta"
)

func assignmentMustNotCompile() {
	var left alpha.SumAValue[int32, string]
	var right beta.SumAValue[int32, string]
	left = right
	_ = left
}
