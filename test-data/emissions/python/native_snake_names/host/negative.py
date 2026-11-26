import native_snake_names
from native_snake_names import create_native_snake_names
from consumer import Host

package = create_native_snake_names(Host())
package.word_api.roundTrip(1)
native_snake_names.kio_lift(lambda value: value)
