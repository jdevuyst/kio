{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, TypeFamilies #-}
module Main where

import qualified CapabilitySum as Package
import qualified CapabilitySum.Host.Modules.Api as Host
import qualified CapabilitySum.Modules.Api as Api

data Context = Context

instance Host.Types Context where
  type Either Context = Int

instance Host.Host Context IO where
  inspect _ (Left value) = pure value
  inspect _ (Right ()) = pure (-1)

main :: IO ()
main = do
  let package = Package.create Context
  present <- Api.query package (Left 73)
  empty <- Api.query package (Right ())
  if (present, empty) == (73, -1) then pure () else fail "incorrect sum observation"
