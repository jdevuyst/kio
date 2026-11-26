module Main where
import Control.Monad (unless)
import Context (App(..))
import Data.IORef
import qualified Archive
import qualified Archive.Host.Modules.Api as Callbacks
import qualified Archive.Modules.Api as Api
import qualified Archive.Modules.Records as Records

main :: IO ()
main = do
  seen <- newIORef []
  let app = App seen
      pkg = Archive.create app :: Archive.Package App IO
      contact :: Records.Former'' App
      contact = Records.Former'' { Records.email = "ada@example.test", Records.name = "Ada" }
  Api.ready pkg
  _ <- Callbacks.lookup app (error "opaque value was forced")
  Callbacks.ping app
  calls <- readIORef seen
  unless (calls == ["lookup", "ping"] && Records.name contact == "Ada") (fail "row or callback")
  putStrLn "former nominal and row ok"
