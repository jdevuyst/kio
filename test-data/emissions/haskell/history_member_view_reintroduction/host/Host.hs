{-# LANGUAGE PatternSynonyms #-}
module Main where
import qualified Collision as Package
import qualified Collision.Types.Api.Box as Box
import qualified Collision.Interface.Views.Members.Api.Box.Mk as Source
import qualified Collision.Interface.Views.Members.Api.Box.Mk' as View
main :: IO ()
main = do
  let package = Package.create () :: Package.Package () IO
  Source.marker package
  value <- Box.mk package ((), ((), ()))
  case value of View.Result () () () -> pure ()
