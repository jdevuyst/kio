module Main where

import qualified Monad as Package
import qualified Monad.Modules.Api as Api

data Context = Context

main :: IO ()
main = do
  result <- Api.identity (Package.create Context) (73 :: Int)
  if result == 73 then pure () else fail "incorrect package result"
