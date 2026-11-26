{-# LANGUAGE EmptyDataDecls #-}
{-# LANGUAGE TypeFamilies #-}

module MissingScalarHost where

import App.Host.Modules.Api (Types(..))

data MissingScalarTypes
data PresentArray a
data PresentTransformer a b

instance Types MissingScalarTypes where
  type Array MissingScalarTypes = PresentArray
  type Transformer MissingScalarTypes = PresentTransformer
