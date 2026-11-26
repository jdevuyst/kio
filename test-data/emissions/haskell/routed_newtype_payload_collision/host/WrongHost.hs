{-# LANGUAGE PackageImports #-}
module Main where
import qualified "kio-build-haskell-routed-newtype-payload-collision" BuildHaskellRoutedNewtypePayloadCollision as P
import qualified "kio-build-haskell-routed-newtype-payload-collision" BuildHaskellRoutedNewtypePayloadCollision.Modules.Consumer as Consumer
import qualified "kio-build-haskell-routed-newtype-payload-collision" BuildHaskellRoutedNewtypePayloadCollision.Types.Modules.Wrong.Box as Wrong

main :: IO ()
main = do
  let pkg = P.create ()
  wrong <- Wrong.mk pkg ((1 :: Int), 2)
  _ <- Consumer.keepBox pkg wrong
  pure ()
