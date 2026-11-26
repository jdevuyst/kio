{-# LANGUAGE KindSignatures, PackageImports #-}
module Main where
import Data.Kind (Type)
import qualified "kio-type" Type as P
import qualified "kio-type" Type.Modules.Main as Api
import qualified NominalHost

type Identity (a :: Type) = a

main :: IO ()
main = do
  let context :: Identity ()
      context = ()
  Api.main (P.create context)
  NominalHost.check
