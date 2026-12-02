{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE PackageImports #-}

import qualified "base" Data.Kind as Base
import "kind-example" Data.Kind (create)
import "kind-example" Data.Kind.Modules.Api (echo)

type Native (a :: Base.Type) = a

main :: Native (IO ())
main = do
  echo (create ())
  putStrLn "standard module root"
