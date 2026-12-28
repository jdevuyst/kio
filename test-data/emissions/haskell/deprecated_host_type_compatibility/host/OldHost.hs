{-# LANGUAGE EmptyDataDecls #-}
{-# LANGUAGE MultiParamTypeClasses #-}
{-# LANGUAGE TypeFamilies #-}

module OldHost where

import App.Host.Modules.Api (Host(..), Types(..))
import qualified App.Interface.Views.Host.Modules.Api.Old as Old

data OldTypes
data OldScalar
data OldArray a
data OldTransformer a b
data Kept a b = Kept a b

instance Types OldTypes where
  type Scalar OldTypes = OldScalar
  type Array OldTypes = OldArray
  type Transformer OldTypes = OldTransformer
  type Legacy OldTypes = Kept

type LegacyUse = Legacy OldTypes

instance Host OldTypes IO where
  old _ (Kept () (), Kept () ()) = pure ()

pair :: Old.Input OldTypes IO
pair = (Kept () (), Kept () ())

invoke :: OldTypes -> IO ()
invoke host = old host pair
