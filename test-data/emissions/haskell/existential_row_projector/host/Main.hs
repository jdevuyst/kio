{-# LANGUAGE RankNTypes #-}

import Data.IORef (modifyIORef', newIORef, readIORef)
import qualified Packed
import qualified Packed.Modules.Api as Api
import qualified Packed.Types.Modules.Api.Choice as Choice
import qualified Packed.Types.Modules.Api.Packed as PackedValue
import qualified Packed.Types.Modules.Api.Read as Reader
import qualified Packed.Types.Modules.Api.Seed as Seed

main :: IO ()
main = do
  let pkg = Packed.create ()
  events <- newIORef []
  seed <- Seed.mk pkg "sealed"
  reader <- Reader.mk pkg (\text -> modifyIORef' events (++ [text]))
  packed <- PackedValue.mk pkg (Api.Surface seed reader)
  let open :: forall p. IO (Api.Surface () IO p -> IO Int)
      open = do
        modifyIORef' events (++ ["opened"])
        pure $ \surface -> do
          value <- Seed.get pkg (Api.seed surface)
          observe <- Reader.get pkg (Api.read surface)
          observe value
          pure 97
  result <- PackedValue.get pkg packed open
  choice <- Choice.mk pkg (Left (Api.Surface seed reader))
  let openChoice :: forall p. IO (Either (Api.Surface () IO p) () -> IO Int)
      openChoice = do
        visit <- open
        pure (either visit (const (pure 0)))
  nested <- Choice.get pkg choice openChoice
  observed <- readIORef events
  if result == 97 && nested == 97 && observed == ["opened", "sealed", "opened", "sealed"]
    then putStrLn "named row opened"
    else fail (show (result, nested, observed))
