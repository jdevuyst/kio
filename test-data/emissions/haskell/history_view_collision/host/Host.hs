{-# LANGUAGE PatternSynonyms #-}
module Main where
import qualified Collision as Package
import qualified Collision.Api as Api
import qualified Collision.Interface.Views.Exports.Api.Foo' as View
main :: IO ()
main = do
  let package = Package.create () :: Package.Package () IO
  value <- Api.foo package ((), ((), ()))
  case value of View.Result () () () -> pure ()
