module Main where

import qualified Address
import qualified Address.Source as Api

main :: IO ()
main = do
  let package = Address.create () :: Address.Package () IO
      address = Api.Address { Api.number = (), Api.street' = () }
  Api.street package
  Api.number' package
  case (Api.number address, Api.street' address) of
    ((), ()) -> pure ()
