{-# LANGUAGE ImpredicativeTypes, PatternSynonyms, RankNTypes, ScopedTypeVariables #-}
module Main where
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Rank_product as Ranked
bad :: (forall a. IO (a -> IO a), ())
bad = Ranked.Result (pure (\(x :: Int) -> pure x)) ()
main :: IO ()
main = pure ()
