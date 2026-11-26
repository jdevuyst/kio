{-# LANGUAGE FlexibleContexts, KindSignatures, PackageImports, RankNTypes #-}
module Main where
import Data.Kind (Type)
import qualified "kio-nominal-generic-carrier" NominalGenericCarrier as P
import qualified "kio-nominal-generic-carrier" NominalGenericCarrier.Modules.Api as Api

direct
  :: forall (h :: Type) (m :: Type -> Type) (a :: Type)
   . (P.HostTypes h, Monad m)
  => P.Package h m -> Api.Some h m a -> m (Api.Some h m a)
direct = Api.direct

nested
  :: forall (h :: Type) (m :: Type -> Type) (a :: Type)
   . (P.HostTypes h, Monad m)
  => P.Package h m -> Either (Api.Some h m a) () -> m (Either (Api.Some h m a) ())
nested = Api.nested

main :: IO ()
main = pure ()
