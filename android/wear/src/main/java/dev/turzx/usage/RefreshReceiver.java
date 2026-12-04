package dev.turzx.usage;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/** A tapped complication asks the phone for a fresh reading, like a tapped tile. */
public final class RefreshReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        EventLog.log(context, "watch", "complication.tap");
        PendingResult pending = goAsync();
        WatchStore.requestRefresh(context, true, pending::finish);
    }
}
