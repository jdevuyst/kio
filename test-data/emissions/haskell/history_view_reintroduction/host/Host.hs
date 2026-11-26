{-# LANGUAGE PatternSynonyms #-}
module Main where

import qualified Collision as Package
import qualified Collision.Api as Api
import qualified Collision.Interface.Views.Exports.Api.Foo as Source
import qualified Collision.Interface.Views.Exports.Api.Foo' as View

main :: IO ()
main = do
  let package = Package.create () :: Package.Package () IO
  Source.marker package
  result <- Api.foo package ((), ((), ()))
  case result of
    View.Result () () () -> pure ()
