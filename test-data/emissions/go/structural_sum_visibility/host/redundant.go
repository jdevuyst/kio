//go:build redundant

package main

import api "demo"

type duplicateValue = api.LabelRankSum[api.Unit, api.Unit]
type encodedRow = api.KioFacade_Sum_K2_B5_LabelB4_Rank_Row[api.Unit, api.Unit]
type encodedProduct = api.KioFacade_Product_K2_B5_LabelB4_Rank[api.Unit, api.Unit]
type oldUnit = api.KioIndexUnit
var oldRank = api.NewKioSum_Rank[api.LabelRankRow[api.Unit, api.Unit]]
type oldCase = api.KioSum_Rank_Case[api.LabelRankRow[api.Unit, api.Unit], api.Unit]
type duplicatePayload = api.LookupResultRecordValue
