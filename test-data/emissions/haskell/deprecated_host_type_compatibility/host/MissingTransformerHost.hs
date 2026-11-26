{-# LANGUAGE EmptyDataDecls #-}
{-# LANGUAGE TypeFamilies #-}

module MissingTransformerHost where

import App.Host.Modules.Api (Types(..))

data MissingTransformerTypes
data PresentScalar
data PresentArray a

instance Types MissingTransformerTypes where
  type Scalar MissingTransformerTypes = PresentScalar
  type Array MissingTransformerTypes = PresentArray
