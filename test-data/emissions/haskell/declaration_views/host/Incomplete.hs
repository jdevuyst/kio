{-# LANGUAGE PatternSynonyms #-}
module Main where
import qualified SubstitutionStableHostShapes.Interface.Views.Host.Modules.Api.Direct_sum as Reply
incomplete :: Either Int (Either Bool Char) -> Int
incomplete value = case value of
  Reply.First _ -> 1
  Reply.Second _ -> 2
main :: IO ()
main = print (incomplete (Left 1))
