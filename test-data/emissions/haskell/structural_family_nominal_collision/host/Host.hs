{-# LANGUAGE DataKinds #-}
{-# LANGUAGE PackageImports #-}

module Main (main) where

import Control.Monad (unless)
import qualified "kio-catalog" Catalog as P
import qualified "kio-catalog" Catalog.Interface as I
import qualified "kio-catalog" Catalog.Modules.Api as Api
import qualified "kio-catalog" Catalog.Types.Modules.Api.Product as Product

fields :: I.Product '[Int, Bool]
fields = (17, True)

main :: IO ()
main = do
  let package = P.create () :: P.Package () IO
  value <- Product.mk package fields :: IO (Api.Product () IO (Int, Bool))
  result <- Product.get package value
  unless (result == (17, True)) (fail (show result))
