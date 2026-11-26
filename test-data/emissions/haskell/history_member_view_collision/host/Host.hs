{-# LANGUAGE PatternSynonyms #-}
module Main where
import qualified Collision as Package
import qualified Collision.Types.Api.Box as Box
import qualified Collision.Types.Api.Locked as Locked
import qualified Collision.Interface.Views.Members.Api.Box.Mk' as View
main :: IO ()
main = do
  let package = Package.create () :: Package.Package () IO
  _ <- Locked.mk package ((), ((), ()))
  value <- Box.mk package ((), ((), ()))
  case value of View.Result () () () -> pure ()
