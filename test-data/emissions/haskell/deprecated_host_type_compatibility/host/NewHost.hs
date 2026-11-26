{-# LANGUAGE EmptyDataDecls #-}
{-# LANGUAGE TypeFamilies #-}

module NewHost where

import App.Host.Modules.Api (Types(..))

data NewTypes
data NewScalar
data NewArray a
data NewTransformer a b

instance Types NewTypes where
  type Scalar NewTypes = NewScalar
  type Array NewTypes = NewArray
  type Transformer NewTypes = NewTransformer
