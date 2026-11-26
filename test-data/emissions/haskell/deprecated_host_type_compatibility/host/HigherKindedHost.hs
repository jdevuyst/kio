{-# LANGUAGE EmptyDataDecls #-}
{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE TypeFamilies #-}

module HigherKindedHost where

import App.Host.Modules.Api (Types(..))
import Data.Kind (Type)

data HigherKindedTypes (a :: Type)
data HigherScalar
data HigherArray a
data HigherTransformer a b

instance Types HigherKindedTypes where
  type Scalar HigherKindedTypes = HigherScalar
  type Array HigherKindedTypes = HigherArray
  type Transformer HigherKindedTypes = HigherTransformer
