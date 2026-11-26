{-# LANGUAGE EmptyDataDecls #-}
{-# LANGUAGE GeneralizedNewtypeDeriving #-}
{-# LANGUAGE TypeFamilies #-}
{-# LANGUAGE MultiParamTypeClasses #-}
{-# LANGUAGE FlexibleInstances #-}

module ConstrainedHost where

import qualified ScopedConstraints as P
import ScopedConstraints.Host.Modules.Producer (Types(..))
import ScopedConstraints.Host.Modules.Decoy (Types(..))
import qualified ScopedConstraints.Host.Modules.Producer as Producer
import qualified ScopedConstraints.Host.Modules.Decoy as Decoy
import qualified ScopedConstraints.Modules.Api as Api

data Marker = Marker
newtype ProducerCount = ProducerCount Integer
  deriving (Num)
data DecoyCount

instance Producer.Types Marker where
  type Count Marker = ProducerCount
instance Decoy.Types Marker where
  type Count Marker = DecoyCount
instance Producer.Host Marker IO where
  consume _ _ = pure ()

host :: Marker
host = Marker

package :: P.Package Marker IO
package = P.create host

direct :: IO ProducerCount
direct = Api.direct package

byUnqualified :: IO ProducerCount
byUnqualified = Api.byUnqualified package

byValue :: IO ProducerCount
byValue = Api.byValue package

byPartial :: IO ProducerCount
byPartial = Api.byPartial package

byClosure :: IO ProducerCount
byClosure = Api.byClosure package
