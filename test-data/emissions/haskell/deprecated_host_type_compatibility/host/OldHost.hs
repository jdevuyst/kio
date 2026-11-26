{-# LANGUAGE EmptyDataDecls #-}
{-# LANGUAGE TypeFamilies #-}

module OldHost where

import App.Host.Modules.Api (Types(..))

data OldTypes
data OldScalar
data OldArray a
data OldTransformer a b
data Kept a b

instance Types OldTypes where
  type Scalar OldTypes = OldScalar
  type Array OldTypes = OldArray
  type Transformer OldTypes = OldTransformer
  type Legacy OldTypes = Kept

type LegacyUse = Legacy OldTypes
