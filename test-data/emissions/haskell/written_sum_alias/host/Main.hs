{-# LANGUAGE FlexibleInstances #-}
{-# LANGUAGE InstanceSigs #-}
{-# LANGUAGE MultiParamTypeClasses #-}
{-# LANGUAGE TypeFamilies #-}

import qualified Contacts
import qualified Contacts.Modules.Api as Api
import qualified Contacts.Host.Modules.Api as Host
import qualified Contacts.Host.Modules.Shapes as Capabilities
import qualified Contacts.Modules.Records as Records
import qualified Contacts.Modules.Records' as Later
import qualified Contacts.Modules.Shapes as Shapes

data App = App

instance Capabilities.Types App where
  type Text App = String

instance Host.Host App IO where
  lookup :: App -> String -> IO (Records.LookupResult App ())
  lookup _ "1" = pure (Left Shapes.Contact { Shapes.name = "Ada", Shapes.email = "ada@example.test" })
  lookup _ _ = pure (Right ())

  old :: App -> Either (Shapes.Contact App) () -> IO (Either (Shapes.Contact App) ())
  old _ = pure

main :: IO ()
main = do
  let pkg = Contacts.create App
  Later.ready pkg
  let display key = do
        result <- Api.findContact pkg key :: IO (Records.LookupResult App ())
        raw <- Api.anonymous pkg result
        case raw of
          Left contact -> putStrLn (Shapes.name contact ++ " <" ++ Shapes.email contact ++ ">")
          Right () -> putStrLn "Contact not found"
  mapM_ display ["1", "0"]
