{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, PatternSynonyms #-}
module Main where
import qualified Collision as Package
import qualified Collision.Host.Api as Host
import qualified Collision.Interface.Views.Host.Api.Foo as Source
import qualified Collision.Interface.Views.Host.Api.Foo' as View

data Context = Context
instance Host.Host Context IO where
  foo _ (View.Input () () ()) = pure ()

main :: IO ()
main = do
  let package = Package.create Context :: Package.Package Context IO
  Source.marker package
  Host.foo Context (View.Input () () ())
