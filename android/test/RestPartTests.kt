package drip.test

import drip.renderer.BoxPart

private fun World.findCard(): BoxPart =
    renderer.view.parts().filterIsInstance<BoxPart>().last {
        it.parts().any { child -> (child as? drip.renderer.TextPart)?.lines?.words?.toString() == "Card" }
    }

internal val restPartTests: List<Pair<String, World.() -> Unit>> = listOf(
    "rest_parts: part stops turn into units and update when the part resizes" to {
        val (left, middleY, width) = main {
            val card = findCard()
            val place = IntArray(2).also(card::getLocationOnScreen)
            Triple(place[0], place[1] + card.height / 2, card.width)
        }
        // Drag right to past halfway of the 300-unit card -> rests at .Part(0.5) = 150 units.
        drag(left + width / 4, middleY, left + width / 4 + width / 2, middleY)
        until("rested at half of 300") { "end=150" in renderer.view.words() }

        // Resize card from 300 units to 200 units, then drag right to .Part(1) = 200 units.
        press("Resize")
        until("card shrunk") { findCard().width < width }
        val (newLeft, newMiddleY, newWidth) = main {
            val shrunk = findCard()
            val place = IntArray(2).also(shrunk::getLocationOnScreen)
            Triple(place[0], place[1] + shrunk.height / 2, shrunk.width)
        }
        drag(newLeft + newWidth / 4, newMiddleY, newLeft + newWidth / 4 + newWidth, newMiddleY)
        until("rested at full 200") { "end=200" in renderer.view.words() }
    },
)
