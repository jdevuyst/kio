module Wrong where

import Host (package)
import qualified PublicAbi.Types.Modules.Api.Pair as Pair

wrong :: IO Bool
wrong = Pair.mk package True
