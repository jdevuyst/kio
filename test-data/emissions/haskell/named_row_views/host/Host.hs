{-# LANGUAGE ImpredicativeTypes, RankNTypes, TypeApplications #-}
module Main where
import Control.Monad (unless)
import Context (App(..), Box(..))
import qualified RowViews
import qualified RowViews.Interface.Views.Exports.Source.Maybe_contact as Reply
import qualified RowViews.Source as Api
import qualified RowViews.Types.Source.Read_only as Readable
import qualified RowViews.Types.Source.Stored as Stored
import qualified RowViews.Types.Source.Write_only as Writable

format :: Api.Contact App -> String
format Api.Contact { Api.email = address, Api.name = person } = person ++ " <" ++ address ++ ">"

polyId :: forall a. IO (a -> IO a)
polyId = pure pure

main :: IO ()
main = do
  let pkg = RowViews.create App :: RowViews.Package App IO
      contact = Api.Contact { Api.email = "ada@example.test", Api.name = "Ada" }
      envelope :: Api.Envelope App Int
      envelope = Api.Envelope { Api.item2 = 42, Api.tag' = "number" }
  reply <- Api.maybeContact pkg (Reply.First contact)
  case reply of
    Reply.First Api.Contact { Api.name = n } -> unless (n == "Ada") (fail "named sum arm")
    Reply.Second () -> fail "wrong sum arm"
  stored <- Stored.mk pkg contact
  row <- Api.expose pkg stored >>= Api.direct pkg
  Box boxed <- Api.boxed pkg (Box row)
  unless (format boxed == "Ada <ada@example.test>" && Api.name row == "Ada")
    (fail "contact fields")
  generic <- Api.envelope pkg envelope
  tag <- Api.tag pkg (Api.tag' generic)
  unless (tag == "number" && Api.item2 generic == 42) (fail "generic fields")
  let directJob :: Api.Job App IO
      directJob = Api.Job "direct" (pure "direct done")
  directResult <- Api.job pkg directJob >>= Api.callback
  Box (Api.Job _ nativeCallback) <- Api.boxedJob pkg (Box (Api.Job "opaque" (\() -> pure "opaque done")))
  nativeResult <- nativeCallback ()
  let ranked :: Api.Ranked IO
      ranked = Api.Ranked polyId ()
  Api.Ranked identity () <- Api.ranked pkg ranked
  polymorphic <- identity @Int >>= (\apply -> apply 42)
  unless (directResult == "direct done" && nativeResult == "opaque done" && polymorphic == 42)
    (fail "callback stage")
  r <- Api.issueReadable pkg "reader"
  w <- Writable.mk pkg "writer"
  o <- Api.issueSecret pkg "hidden"
  protected <- Api.access pkg (Api.Access r w o)
  text <- Readable.get pkg (Api.readOnly protected)
  unless (text == "reader") (fail "readable field")
  putStrLn "source-owned rows ok"
