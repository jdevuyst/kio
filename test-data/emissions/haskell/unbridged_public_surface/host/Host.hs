{-# LANGUAGE PackageImports #-}
module Main where
import qualified "unbridged-public-surface" UnbridgedPublicSurface as Package
import qualified "unbridged-public-surface" UnbridgedPublicSurface.Modules.Api as Api

main :: IO ()
main = Api.main (Package.create ())
