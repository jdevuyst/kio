{-# LANGUAGE FlexibleInstances #-}
{-# LANGUAGE MultiParamTypeClasses #-}
module Main where
import qualified Collision as Package
import qualified Collision.Host.Api as Host
import qualified Collision.Interface.Views.Host.Api.First as First
import qualified Collision.Interface.Views.Host.Api.Second' as Second

data Context = Context
instance Host.Host Context IO where
  current _ _ = pure ()
retained :: Context -> (((), ()), ((), ())) -> IO ()
retained = Host.second
main :: IO ()
main = do
  let package = Package.create Context :: Package.Package Context IO
  let _ = retained
  First.marker package
  Second.marker package
