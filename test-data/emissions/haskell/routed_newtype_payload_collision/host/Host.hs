{-# LANGUAGE FlexibleContexts, KindSignatures, PackageImports, RankNTypes #-}
module Main where
import Data.Kind (Type)
import qualified "kio-build-haskell-routed-newtype-payload-collision" BuildHaskellRoutedNewtypePayloadCollision as P
import qualified "kio-build-haskell-routed-newtype-payload-collision" BuildHaskellRoutedNewtypePayloadCollision.Modules.Actual as Actual
import qualified "kio-build-haskell-routed-newtype-payload-collision" BuildHaskellRoutedNewtypePayloadCollision.Modules.Consumer as Consumer
import qualified "kio-build-haskell-routed-newtype-payload-collision" BuildHaskellRoutedNewtypePayloadCollision.Types.Modules.Actual.Box as Box

keepBox
  :: forall (h :: Type) (m :: Type -> Type) (a :: Type)
   . (P.HostTypes h, Monad m)
  => P.Package h m -> Actual.Box h m a -> m (Actual.Box h m a)
keepBox = Consumer.keepBox

main :: IO ()
main = do
  let pkg = P.create ()
  value <- Box.mk pkg (42 :: Int)
  result <- keepBox pkg value >>= Box.get pkg
  if result == 42 then pure () else error "wrong routed newtype"
