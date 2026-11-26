module Main where
import qualified Collision.Host.Api as Host
main :: IO ()
main = Host.first `seq` pure ()
