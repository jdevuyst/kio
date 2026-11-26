{-# LANGUAGE KindSignatures, PackageImports #-}
module NominalHost (check) where
import Data.Kind (Type)
import qualified "kio-kio-type-under-lowerapi-under-under-box" KioType_api__Box as P
import qualified "kio-kio-type-under-lowerapi-under-under-box" KioType_api__Box.Modules.Api as Api
import qualified "kio-kio-type-under-lowerapi-under-under-box" KioType_api__Box.Types.Modules.Api.Box as Box

type ExportedBox (h :: Type) (m :: Type -> Type) = Api.Box h m

check :: IO ()
check = do
  let pkg = P.create ()
  value <- Box.mk pkg (42 :: Int)
  let typed :: ExportedBox () IO Int
      typed = value
  result <- Box.get pkg typed
  if result == 42 then pure () else error "incorrect nominal roundtrip"
