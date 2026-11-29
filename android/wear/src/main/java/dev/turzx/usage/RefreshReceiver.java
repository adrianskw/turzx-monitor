package dev.turzx.usage;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/** A tapped complication asks the phone for a fresh reading, like a tapped tile. */
public final class RefreshReceiver extends BroadcastReceiver {
    /** A lingering waiting agent has run out its time: redraw the complications, nothing more. */
    static final String EXPIRE = "dev.turzx.usage.EXPIRE_LINGER";

    @Override
    public void onReceive(Context context, Intent intent) {
        if (EXPIRE.equals(intent.getAction())) {
            EventLog.log(context, "watch", "linger.expire");
            AgentComplication.updateAll(context);
        } else {
            EventLog.log(context, "watch", "complication.tap");
            WatchStore.requestRefresh(context, true);
        }
    }
}
