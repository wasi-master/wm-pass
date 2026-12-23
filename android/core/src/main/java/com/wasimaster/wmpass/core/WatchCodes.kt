package com.wasimaster.wmpass.core

/** Which codes a paired watch gets, and in what order. */
object WatchCodes {
    /** As many as fit in one answer and in a short scroll on a wrist. */
    const val MOST = 20

    /**
     * The ids to ask codes for: favorites and pinned items first, then the rest as the vault lists
     * them. A counter-based code stays on the phone, since showing one uses it up.
     */
    fun chosen(entries: List<Summary>): List<String> {
        val (first, rest) = entries.filter { it.hasOtp && !it.hotp }.partition { it.favourite || it.pinned }
        return (first + rest).take(MOST).map { it.id }
    }

    /** [rows], which come in the vault's order, back in the order of [ids]. One with no code is left out. */
    fun inOrder(ids: List<String>, rows: List<OtpRow>): List<OtpRow> {
        val byId = rows.filter { it.code != null }.associateBy { it.id }
        return ids.mapNotNull { byId[it] }
    }
}
