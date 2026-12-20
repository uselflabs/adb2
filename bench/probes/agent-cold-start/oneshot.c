/* oneshot: print one property, like `getprop NAME`, as a tiny exec'd binary (cost of exec: + fork of
 * a small static program, no shell builtins). */
#include <stdio.h>
#include <sys/system_properties.h>
int main(int c, char **v) { char b[PROP_VALUE_MAX + 1] = ""; if (c > 1) __system_property_get(v[1], b); puts(b); return 0; }
