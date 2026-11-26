{-# LANGUAGE EmptyDataDecls #-}
{-# LANGUAGE TypeFamilies #-}

module MissingArrayHost where

import App.Host.Modules.Api (Types(..))

data MissingArrayTypes
data PresentScalar
data PresentTransformer a b

instance Types MissingArrayTypes where
  type Scalar MissingArrayTypes = PresentScalar
  type Transformer MissingArrayTypes = PresentTransformer
