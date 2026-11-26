{-# LANGUAGE TypeFamilies #-}
module Context (App(..), Box(..)) where
import qualified RowViews.Host.Source as Host

data App = App
data Box a = Box a
instance Host.Types App where
  type Text App = String
  type Box App = Box
