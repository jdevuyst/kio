{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, TypeFamilies #-}
module Context (App(..)) where
import Data.IORef
import qualified Archive.Host.Modules.Api as Callbacks
import qualified Archive.Host.Modules.Atoms as Atoms
import qualified Archive.Modules.Records as Records

newtype App = App (IORef [String])

instance Atoms.Types App where
  type Text App = String

lookupFormer :: App -> Records.Former App IO -> IO (Records.Former App IO)
lookupFormer (App seen) value = modifyIORef' seen (++ ["lookup"]) >> pure value

instance Callbacks.Types App

instance Callbacks.Host App IO where
  lookup = lookupFormer
  ping (App seen) = modifyIORef' seen (++ ["ping"])
