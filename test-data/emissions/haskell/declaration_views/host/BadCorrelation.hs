{-# LANGUAGE FlexibleInstances, ImpredicativeTypes, PatternSynonyms, RankNTypes, TypeFamilies #-}
module Main where
import SubstitutionStableHostShapes.Host.Modules.Api (Types(..))
import qualified SubstitutionStableHostShapes.Host.Modules.Api as H
import SubstitutionStableHostShapes.Host.Modules.Other (Types(..))
import qualified SubstitutionStableHostShapes.Host.Modules.Other as Other
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Echo_pair as Echo

data Context
instance H.Types Context where
  type Box Context = Maybe
  type Token Context = String
instance Other.Types Context where
  type OtherToken Context = String

bad :: Echo.Result Context IO
bad = Echo.Result "chosen" (pure (\_ -> pure (3 :: Int)))
main :: IO ()
main = pure ()
