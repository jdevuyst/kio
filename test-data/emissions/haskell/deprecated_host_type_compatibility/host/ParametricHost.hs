{-# LANGUAGE EmptyDataDecls #-}
{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE TypeFamilies #-}

module ParametricHost where

import App.Host.Modules.Api (Types(..))
import Data.Kind (Type)

data ParametricTypes
  (scalar :: Type)
  (array :: Type -> Type)
  (transformer :: Type -> Type -> Type)

instance Types (ParametricTypes scalar array transformer) where
  type Scalar (ParametricTypes scalar array transformer) = scalar
  type Array (ParametricTypes scalar array transformer) = array
  type Transformer (ParametricTypes scalar array transformer) = transformer
