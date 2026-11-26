{-# LANGUAGE EmptyDataDecls #-}
{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE TypeFamilies #-}
{-# LANGUAGE UndecidableInstances #-}

module StuckFamilyHost where

import App.Host.Modules.Api (Types(..))
import Data.Kind (Type)

data StuckTypes
type family StuckScalar (h :: Type) :: Type
type family StuckArray (h :: Type) :: Type -> Type
type family StuckTransformer (h :: Type) :: Type -> Type -> Type

instance Types StuckTypes where
  type Scalar StuckTypes = StuckScalar StuckTypes
  type Array StuckTypes = StuckArray StuckTypes
  type Transformer StuckTypes = StuckTransformer StuckTypes
