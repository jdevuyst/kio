{-# LANGUAGE MultiParamTypeClasses #-}
module Main where

import qualified Probe
import qualified Probe.Host.Modules.Api as Provider
import qualified Probe.Modules.Api as Api

newtype Host = Host Char

instance Provider.Host Host IO where
  touch (Host name) = putChar name
  decorate (Host name) callback = do
    putChar name
    pure $ \value -> do
      putChar '('
      result <- callback value
      putChar ')'
      pure result

main :: IO ()
main = do
  let a = Probe.create (Host 'A') :: Probe.Package Host IO
  saved <- Api.capture a
  let b = Probe.create (Host 'B') :: Probe.Package Host IO
  Api.deliver b saved
  Api.capture b >>= Api.deliver a
  Api.deliver b saved
  chain <- Api.relay b saved
  let c = Probe.create (Host 'C') :: Probe.Package Host IO
  Api.deliver c chain
  Api.deliver a chain
  Api.relay a chain >>= Api.relay c >>= Api.deliver b
  Api.resume b saved
  putStrLn ""
