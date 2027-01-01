package org.nemo

import uniffi.nemo.NemoClient
import java.io.File
import java.net.URI
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFails
import kotlin.test.assertNotSame
import kotlin.test.assertSame
import kotlin.test.assertTrue

class ExchangeTest {
    @Test
    fun twoVaultDirsExchangeTextViaLocalServer() {
        val root = repoRoot()
        val lib = File(root, "target/debug/$engineLibName")
        assertTrue(lib.isFile, "build nemo-ffi first ($engineLibName)")
        System.setProperty("jna.library.path", lib.parentFile.absolutePath)

        val server = File(root, "target/debug/nemo-server")
        assertTrue(server.isFile, "build nemo-server first")
        val listen = "127.0.0.1:18787"
        val proc = ProcessBuilder(server.absolutePath)
            .directory(root)
            .redirectErrorStream(true)
            .apply {
                environment()["NEMO_LISTEN"] = listen
                environment()["NEMO_S2S_LISTEN"] = "127.0.0.1:19443"
                environment().remove("DATABASE_URL")
            }
            .start()
        try {
            waitForBundle("http://$listen/v1/bundle")
            val leftDir = Files.createTempDirectory("nemo-left-").toFile()
            val rightDir = Files.createTempDirectory("nemo-right-").toFile()
            val pass = "correct horse"
            val home = "http://$listen"

            val left = NemoClient.createAt(leftDir.absolutePath, pass, ByteArray(0))
            val right = NemoClient.createAt(rightDir.absolutePath, pass, ByteArray(0))
            left.takeRevocationMnemonic()
            right.takeRevocationMnemonic()
            left.register(home)
            right.register(home)
            val uri = left.mintShareUri()
            assertTrue(uri.startsWith("nemo:1:"))
            val preview = right.previewContact(uri)
            assertEquals(left.fingerprint(), preview.fingerprint)
            val leftId = left.identityIdHex()
            right.addContact(uri, "Left")
            right.sendText(leftId, "hello from right")
            val first = left.fetchNow()
            assertEquals(1, first.size)
            assertEquals("hello from right", first[0].text)
            right.sendFile(leftId, "note.txt", "text/plain", "hello file".toByteArray())
            val file = left.fetchNow()
            assertEquals(1, file.size)
            assertEquals("note.txt", file[0].fileName)
            assertEquals("hello file", file[0].fileBytes.decodeToString())

            // The Add panel: a new group invites a contact, who answers from their side.
            val stranger = "00".repeat(32)
            val group = right.createGroup("crew")
            val invites = right.inviteToGroup(group, listOf(leftId, stranger))
            assertEquals(listOf(leftId), invites.sent.map { it.convId })
            assertEquals(listOf(stranger), invites.missed)
            val invite = left.fetchNow().single().text
            assertEquals(NemoLink.Invite(invite), readLink("Join us: $invite", left.fingerprint(), left::previewContact))
            val request = left.joinRequestFor(invite)
            assertTrue(isJoinRequestUri(request))
            // An invite works once, so sending it again must not accept it again.
            assertEquals(request, left.joinRequestFor(request))
            left.sendText(right.identityIdHex(), request)
            right.admitJoin(right.fetchNow().single().text)
            assertEquals(2, right.groupMembers(group).size)
            left.fetchNow()

            left.close()
            right.close()

            val left2 = NemoClient.openAt(leftDir.absolutePath, pass, ByteArray(0))
            val right2 = NemoClient.openAt(rightDir.absolutePath, pass, ByteArray(0))
            assertEquals(home, left2.homeUrl())
            right2.sendText(leftId, "still there")
            val second = left2.fetchNow()
            assertEquals(1, second.size)
            assertEquals("still there", second[0].text)
            left2.close()
            right2.close()
            leftDir.deleteRecursively()
            rightDir.deleteRecursively()
        } finally {
            proc.destroy()
            proc.waitFor()
        }
    }

    @Test
    fun unlockingAgainKeepsTheConnection() {
        System.setProperty("jna.library.path", File(repoRoot(), "target/debug").absolutePath)
        val dir = Files.createTempDirectory("nemo-unlock").toFile()
        val pass = "correct horse"
        val connected = NemoClient.createAt(dir.absolutePath, pass, ByteArray(0))
        VaultStores.getOrCreate(dir, connected)
        try {
            assertSame(connected, openVault(dir, pass))
            assertFails { openVault(dir, "wrong horse") }
            assertSame(connected, VaultStores.findByPath(dir)?.client)
        } finally {
            VaultStores.remove(dir)
        }
        // Nothing is connected any more, as after a start of the app.
        val fresh = openVault(dir, pass)
        assertNotSame(connected, fresh)
        fresh.close()
        connected.close()
        dir.deleteRecursively()
    }

    @Test
    fun threeClientsGroupJoinRestartAndRemove() {
        val root = repoRoot()
        val lib = File(root, "target/debug/$engineLibName")
        assertTrue(lib.isFile, "build nemo-ffi first ($engineLibName)")
        System.setProperty("jna.library.path", lib.parentFile.absolutePath)

        val server = File(root, "target/debug/nemo-server")
        assertTrue(server.isFile, "build nemo-server first")
        val listen = "127.0.0.1:18788"
        val proc = ProcessBuilder(server.absolutePath)
            .directory(root)
            .redirectErrorStream(true)
            .apply {
                environment()["NEMO_LISTEN"] = listen
                environment()["NEMO_S2S_LISTEN"] = "127.0.0.1:19444"
                environment().remove("DATABASE_URL")
            }
            .start()
        try {
            waitForBundle("http://$listen/v1/bundle")
            val aliceDir = Files.createTempDirectory("nemo-ga-").toFile()
            val bobDir = Files.createTempDirectory("nemo-gb-").toFile()
            val carolDir = Files.createTempDirectory("nemo-gc-").toFile()
            val pass = "correct horse"
            val home = "http://$listen"

            val alice = NemoClient.createAt(aliceDir.absolutePath, pass, ByteArray(0))
            val bob = NemoClient.createAt(bobDir.absolutePath, pass, ByteArray(0))
            val carol = NemoClient.createAt(carolDir.absolutePath, pass, ByteArray(0))
            alice.takeRevocationMnemonic()
            bob.takeRevocationMnemonic()
            carol.takeRevocationMnemonic()
            alice.register(home)
            bob.register(home)
            carol.register(home)

            val gid = alice.createGroup("crew")
            val invite = alice.mintGroupInvite(gid)
            assertTrue(invite.startsWith("nemo-g:1:"))
            val join = bob.acceptGroupInvite(invite)
            assertTrue(join.startsWith("nemo-j:1:"))
            val carolDenied = runCatching { carol.acceptGroupInvite(invite) }.exceptionOrNull()
            assertTrue(carolDenied?.message.orEmpty().lowercase().contains("denied"))

            val bobCred = alice.admitJoin(join)
            bob.fetchNow()
            alice.sendGroupText(gid, "hello crew")
            val first = bob.fetchNow()
            assertEquals(1, first.size)
            assertEquals("hello crew", first[0].text)
            assertEquals(gid, first[0].convId)

            val sentFile = alice.sendGroupFile(gid, "crew.bin", "application/octet-stream", "group-bytes".toByteArray())
            val groupFile = bob.fetchNow().first { it.fileName == "crew.bin" }
            assertEquals("group-bytes", groupFile.fileBytes.decodeToString())

            alice.close()
            val alice2 = NemoClient.openAt(aliceDir.absolutePath, pass, ByteArray(0))
            assertEquals("crew", alice2.listGroups().first { it.groupId == gid }.nickname)
            alice2.sendGroupText(gid, "after reopen")
            val second = bob.fetchNow()
            assertEquals(1, second.size)
            assertEquals("after reopen", second[0].text)

            alice2.removeGroupMember(gid, bobCred)
            val bobDenied = runCatching { bob.sendGroupText(gid, "still here") }.exceptionOrNull()
            assertTrue(bobDenied?.message.orEmpty().lowercase().contains("denied"))
            val bobDeniedFile = runCatching { bob.fetchGroupFile(gid, sentFile.fetchToken) }.exceptionOrNull()
            assertTrue(bobDeniedFile?.message.orEmpty().lowercase().contains("denied"))

            // The card of a new invite can be accepted again, and brings Bob back.
            bob.fetchNow()
            assertEquals(setOf(gid), bob.listGroups().left())
            alice2.admitJoin(bob.acceptGroupInvite(alice2.mintGroupInvite(gid)))
            alice2.sendGroupText(gid, "hello again")
            assertEquals(listOf("hello again"), bob.fetchNow().map { it.text })
            assertEquals(emptySet(), bob.listGroups().left())

            alice2.close()
            bob.close()
            carol.close()
            aliceDir.deleteRecursively()
            bobDir.deleteRecursively()
            carolDir.deleteRecursively()
        } finally {
            proc.destroy()
            proc.waitFor()
        }
    }

    @Test
    fun groupJoinRelayViaOneToOneText() {
        val root = repoRoot()
        val lib = File(root, "target/debug/$engineLibName")
        assertTrue(lib.isFile, "build nemo-ffi first ($engineLibName)")
        System.setProperty("jna.library.path", lib.parentFile.absolutePath)

        val server = File(root, "target/debug/nemo-server")
        assertTrue(server.isFile, "build nemo-server first")
        val listen = "127.0.0.1:18789"
        val proc = ProcessBuilder(server.absolutePath)
            .directory(root)
            .redirectErrorStream(true)
            .apply {
                environment()["NEMO_LISTEN"] = listen
                environment()["NEMO_S2S_LISTEN"] = "127.0.0.1:19445"
                environment().remove("DATABASE_URL")
            }
            .start()
        try {
            waitForBundle("http://$listen/v1/bundle")
            val aliceDir = Files.createTempDirectory("nemo-ra-").toFile()
            val bobDir = Files.createTempDirectory("nemo-rb-").toFile()
            val pass = "correct horse"
            val home = "http://$listen"

            val alice = NemoClient.createAt(aliceDir.absolutePath, pass, ByteArray(0))
            val bob = NemoClient.createAt(bobDir.absolutePath, pass, ByteArray(0))
            alice.takeRevocationMnemonic()
            bob.takeRevocationMnemonic()
            alice.register(home)
            bob.register(home)
            // 1:1 channels for the auto-relay variant (both directions).
            val aliceCard = alice.mintShareUri()
            bob.addContact(aliceCard, "Alice")
            val aliceId = alice.identityIdHex()
            val bobCard = bob.mintShareUri()
            alice.addContact(bobCard, "Bob")
            val bobId = bob.identityIdHex()

            val gid = alice.createGroup("relay crew")
            val invite = alice.mintGroupInvite(gid)
            assertTrue(invite.startsWith("nemo-g:1:"))

            // Auto-relay leg 1: the invite travels as plain 1:1 text.
            alice.sendText(bobId, invite)
            val relayedInvite = bob.fetchNow().firstOrNull { it.text.startsWith("nemo-g:1:") }
            assertTrue(relayedInvite != null, "bob receives the relayed invite as 1:1 text")
            val join = bob.acceptGroupInvite(relayedInvite.text)
            assertTrue(join.startsWith("nemo-j:1:"))

            // Auto-relay: the join request travels as plain 1:1 text.
            bob.sendText(aliceId, join)
            val relayed = alice.fetchNow().firstOrNull { it.text.startsWith("nemo-j:1:") }
            assertTrue(relayed != null, "alice receives the relayed join request as 1:1 text")

            // Manual paste variant still works: admit from the received text.
            alice.admitJoin(relayed.text)
            alice.sendGroupText(gid, "welcome via relay")
            val first = bob.fetchNow()
            assertEquals(1, first.size)
            assertEquals("welcome via relay", first[0].text)

            alice.close()
            bob.close()
            aliceDir.deleteRecursively()
            bobDir.deleteRecursively()
        } finally {
            proc.destroy()
            proc.waitFor()
        }
    }

    private fun repoRoot(): File {
        var dir = File(System.getProperty("user.dir")).absoluteFile
        repeat(8) {
            if (File(dir, "crates/nemo-ffi").isDirectory) return dir
            dir = dir.parentFile ?: return File(".")
        }
        return File(".")
    }

    private fun waitForBundle(url: String) {
        val deadline = System.currentTimeMillis() + 15_000
        var last: Exception? = null
        while (System.currentTimeMillis() < deadline) {
            try {
                URI(url).toURL().openStream().use { it.readBytes() }
                return
            } catch (e: Exception) {
                last = e
                Thread.sleep(100)
            }
        }
        throw IllegalStateException("server did not start", last)
    }
}
