{-# LANGUAGE PackageImports #-}
module Main where
import qualified "unbridged-public-surface" UnbridgedPublicSurface.Modules.Hidden as Hidden

main :: IO ()
main = Hidden.hiddenPair undefined ((), ()) >> pure ()
