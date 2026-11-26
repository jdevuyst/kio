module Main where
import Control.Monad (unless)
import Context (App(..))
import Data.IORef
import qualified Archive
import qualified Archive.Host.Modules.Api as Callbacks
import qualified Archive.Modules.Records as Records
import qualified Archive.Types.Modules.Records.Former as Former

main :: IO ()
main = do
  seen <- newIORef []
  let app = App seen
      pkg = Archive.create app :: Archive.Package App IO
  original <- Former.mk pkg "Ada"
  result <- Callbacks.lookup app original >>= Records.describe pkg
  calls <- readIORef seen
  unless (result == "Ada" && calls == ["lookup"]) (fail "reintroduced nominal")
  putStrLn "reintroduced nominal ok"
