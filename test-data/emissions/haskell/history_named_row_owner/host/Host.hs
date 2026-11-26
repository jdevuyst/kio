{-# LANGUAGE PatternSynonyms #-}
module Main where

import qualified Collision
import qualified Collision.Api as Api
import qualified Collision.Interface.Views.Exports.Api.Foo as Owner

main :: IO ()
main = do
  let pkg = Collision.create () :: Collision.Package () IO
  Api.Contact () () <- Api.foo pkg (Api.Contact () ())
  Owner.marker pkg
  putStrLn "named row and source module are available"
