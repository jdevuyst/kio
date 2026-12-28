{-# LANGUAGE FlexibleInstances #-}
{-# LANGUAGE MultiParamTypeClasses #-}
{-# LANGUAGE PatternSynonyms #-}
module Main where
import qualified App as Package
import qualified App.Host.Modules.Api as Host
import qualified App.Interface.Views.Host.Modules.Api.First as First
import qualified App.Interface.Views.Host.Modules.Api.Legacy as Legacy
import qualified App.Interface.Views.Exports.Modules.Api.Take as Take
import qualified App.Modules.Api as Api

data Context = Context
instance Host.Types Context
instance Host.Host Context IO where
  first _ (First.Input () () ()) = pure ()

main :: IO ()
main = do
  let package = Package.create Context :: Package.Package Context IO
  Api.take package (Take.Input () () ())
  case ((), ((), ())) of Legacy.Input () () () -> pure ()
