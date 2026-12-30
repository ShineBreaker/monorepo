#include "plugin.hpp"

#include "domain_object.hpp"
#include "list_model.hpp"
#include "nosd_core.hpp"
#include "ring_series.hpp"
#include "subscription.hpp"

#include <QQmlEngine>
#include <QtQml/qqml.h>

void NosdCorePlugin::registerTypes(const char *uri)
{
    qmlRegisterSingletonType<NosdCore>(
        uri, 1, 0, "NosdCore",
        [](QQmlEngine *engine, QJSEngine *) -> QObject * { return new NosdCore(engine); });
    qmlRegisterType<NosdSubscription>(uri, 1, 0, "NosdSubscription");
    qmlRegisterUncreatableType<NosdTopicState>(
        uri, 1, 0, "NosdTopicState", QStringLiteral("NosdTopicState is created by NosdCore"));
    qmlRegisterUncreatableType<NosdListModel>(
        uri, 1, 0, "NosdListModel", QStringLiteral("NosdListModel is created by NosdCore"));
    qmlRegisterUncreatableType<NosdRingSeries>(
        uri, 1, 0, "NosdRingSeries", QStringLiteral("NosdRingSeries is created by NosdCore"));
    qmlRegisterUncreatableType<NosdSpectrum>(
        uri, 1, 0, "NosdSpectrum", QStringLiteral("NosdSpectrum is created by NosdCore"));
}
