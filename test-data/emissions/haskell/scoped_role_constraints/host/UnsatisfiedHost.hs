module UnsatisfiedHost where

import SafeHost (ProducerCount, package)
import qualified ScopedConstraints.Modules.Api as Api

invalid :: IO ProducerCount
invalid = Api.direct package
