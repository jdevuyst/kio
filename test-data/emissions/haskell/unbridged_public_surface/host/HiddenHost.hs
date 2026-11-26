{-# LANGUAGE PackageImports #-}
module Main where
import qualified "kio-unbridged-public-surface" UnbridgedPublicSurface.Modules.Hidden as Hidden

main :: IO ()
main = Hidden.hiddenPair undefined ((), ()) >> pure ()
