package app.motile

import java.net.URL
import java.util.Properties
import org.robolectric.internal.dependency.DependencyJar
import org.robolectric.internal.dependency.DependencyResolver
import org.robolectric.plugins.LegacyDependencyResolver

/** Fetches Android's jars as Robolectric does, but asks again when Maven Central refuses, as it does now and then. */
class PatientJars(properties: Properties) : DependencyResolver {
    private val jars = LegacyDependencyResolver(properties)

    override fun getLocalArtifactUrl(jar: DependencyJar): URL {
        for (seconds in listOf(5L, 10L, 20L)) {
            try {
                return jars.getLocalArtifactUrl(jar)
            } catch (_: AssertionError) {
                Thread.sleep(seconds * 1000)
            }
        }
        return jars.getLocalArtifactUrl(jar)
    }
}
