{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, PackageImports, TypeFamilies #-}
module Main where
import Prelude hiding (String)
import qualified "text" Data.Text as T
import qualified "kio-host-string" HostString as Package
import "kio-host-string" HostString.Host.Modules.Api (Types(..))
import qualified "kio-host-string" HostString.Host.Modules.Api as Host
import qualified "kio-host-string" HostString.Modules.Api as Api

data Context = Context
instance Host.Types Context where
  type String Context = T.Text

main :: IO ()
main = do
  result <- Api.echo (Package.create Context) (T.pack "ok")
  if result == T.pack "ok" then pure () else error "incorrect echo"
